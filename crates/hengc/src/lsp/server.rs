//! 语言服务器主循环。
//!
//! 诊断复用 `checks::check_source`，因此与 `hengc check` 的结论一致。

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

use crate::diagnostic::Diagnostic;

use super::rpc::{error_response, notification, response, write_message, Message};

/// 语言服务器状态。
pub struct Server {
    /// 打开的文档：URI → 文本。
    docs: HashMap<String, String>,
    root: Option<PathBuf>,
    /// 项目索引：磁盘上扫描到的 .heng 文件（路径 → 文本）。
    project: HashMap<PathBuf, String>,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Server {
            docs: HashMap::new(),
            root: None,
            project: HashMap::new(),
        }
    }

    /// 设置工程根目录（来自 `heng.toml`）并扫描项目文件。
    pub fn set_root(&mut self, dir: &std::path::Path) {
        self.scan_project(dir);
        self.root = Some(dir.to_path_buf());
    }

    /// 处理一条消息；返回 `false` 表示应当退出。
    pub fn handle(&mut self, msg: &Message, out: &mut impl Write) -> bool {
        match msg.method.as_str() {
            "initialize" => {
                if let Some(root) = msg.params.get("rootUri").and_then(|v| v.as_str()) {
                    let dir = uri_to_path(root);
                    self.scan_project(&dir);
                    self.root = Some(dir);
                }
                let result = serde_json::json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "completionProvider": {"triggerCharacters": ["."]},
                        "definitionProvider": true,
                        "hoverProvider": true,
                        "documentSymbolProvider": true,
                    },
                    "serverInfo": {"name": "hengc", "version": env!("CARGO_PKG_VERSION")},
                });
                if let Some(id) = &msg.id {
                    let _ = write_message(out, &response(id.clone(), result));
                }
                true
            }
            "initialized" => true,
            "shutdown" => {
                if let Some(id) = &msg.id {
                    let _ = write_message(out, &response(id.clone(), serde_json::json!(null)));
                }
                true
            }
            "exit" => false,
            "textDocument/didOpen" | "textDocument/didChange" | "textDocument/didSave" => {
                self.sync_document(&msg.method, &msg.params);
                // 跨文件改动可能影响别的文档，因此推送所有已打开文档。
                self.publish_all(out);
                true
            }
            "textDocument/completion" => {
                self.on_completion(msg, out);
                true
            }
            "textDocument/definition" => {
                self.on_definition(msg, out);
                true
            }
            "textDocument/hover" => {
                self.on_hover(msg, out);
                true
            }
            "textDocument/documentSymbol" => {
                self.on_document_symbol(msg, out);
                true
            }
            other => {
                if let Some(id) = &msg.id {
                    let _ = write_message(
                        out,
                        &error_response(
                            id.clone(),
                            -32601,
                            &format!("Method not found: {}", other),
                        ),
                    );
                }
                true
            }
        }
    }

    /// 同步文档内容。
    fn sync_document(&mut self, method: &str, params: &serde_json::Value) {
        let uri = match params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
        {
            Some(u) => u.to_string(),
            None => return,
        };
        match method {
            "textDocument/didOpen" => {
                if let Some(text) = params
                    .get("textDocument")
                    .and_then(|t| t.get("text"))
                    .and_then(|t| t.as_str())
                {
                    self.docs.insert(uri, text.to_string());
                }
            }
            "textDocument/didChange" => {
                if let Some(text) = params
                    .get("contentChanges")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("text"))
                    .and_then(|t| t.as_str())
                {
                    self.docs.insert(uri, text.to_string());
                }
            }
            other => {
                let _ = other;
            }
        }
    }

    /// 计算并推送某文档的诊断。
    pub fn publish(&self, uri: &str, out: &mut impl Write) {
        let text = match self.docs.get(uri) {
            Some(t) => t,
            None => return,
        };
        // 项目级检查（含跨文件）；把诊断归属到对应文件。
        let path = uri_to_path(uri);
        let all = self.recheck();
        let diags: Vec<Diagnostic> = all
            .into_iter()
            .filter(|(p, _)| *p == path)
            .map(|(_, d)| d)
            .collect();
        let items: Vec<serde_json::Value> =
            diags.iter().map(|d| diagnostic_to_lsp(d, text)).collect();
        let params = serde_json::json!({
            "uri": uri,
            "diagnostics": items,
        });
        let _ = write_message(
            out,
            &notification("textDocument/publishDiagnostics", params),
        );
    }

    /// 扫描项目目录下的 `.heng` 文件。
    fn scan_project(&mut self, dir: &std::path::Path) {
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let entries = match std::fs::read_dir(&d) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    // 跳过构建产物目录。
                    if p.file_name()
                        .map(|n| n == "target" || n == ".git")
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    stack.push(p);
                } else if p.extension().and_then(|s| s.to_str()) == Some("heng") {
                    if let Ok(text) = std::fs::read_to_string(&p) {
                        self.project.insert(p, text);
                    }
                }
            }
        }
    }

    /// 项目级检查：项目索引 + 打开文档（打开文档的文本优先）。
    pub fn recheck(&self) -> Vec<(PathBuf, Diagnostic)> {
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        let mut seen: Vec<PathBuf> = Vec::new();
        // 打开文档优先。
        for (uri, text) in &self.docs {
            let p = uri_to_path(uri);
            files.push((p.clone(), text.clone()));
            seen.push(p);
        }
        for (p, text) in &self.project {
            if !seen.contains(p) {
                files.push((p.clone(), text.clone()));
            }
        }
        if files.is_empty() {
            return Vec::new();
        }
        crate::checks::check_texts(&files)
    }

    /// 推送所有已打开文档的诊断（跨文件改动可能影响别的文档）。
    pub fn publish_all(&self, out: &mut impl Write) {
        for uri in self.docs.keys() {
            self.publish(uri, out);
        }
    }

    /// 补全：关键字 + 项目符号（类型/状态/枚举/schema/rule）。
    fn on_completion(&self, msg: &Message, out: &mut impl Write) {
        let uri = match document_uri(&msg.params) {
            Some(u) => u,
            None => return,
        };
        let text = self.docs.get(&uri).cloned().unwrap_or_default();
        let ast =
            crate::parser::Parser::new(crate::lexer::Lexer::new(&text).tokenize()).parse_program();

        let mut items: Vec<serde_json::Value> = Vec::new();
        for kw in [
            "rule",
            "type",
            "state",
            "schema",
            "enum",
            "intent",
            "contract",
            "effects",
            "impl",
            "transaction",
            "requires",
            "checks",
            "ensures",
            "context",
            "idempotency",
        ] {
            items.push(serde_json::json!({"label": kw, "kind": 14}));
        }
        for t in &ast.types {
            items.push(serde_json::json!({"label": t.name, "kind": 7, "detail": "type"}));
        }
        for st in &ast.states {
            items.push(serde_json::json!({"label": st.name, "kind": 13, "detail": "state"}));
        }
        for e in &ast.enums {
            items.push(serde_json::json!({"label": e.name, "kind": 13, "detail": "enum"}));
        }
        for sc in &ast.schemas {
            items.push(serde_json::json!({"label": sc.entity, "kind": 22, "detail": "schema"}));
        }
        for r in &ast.rules {
            items.push(serde_json::json!({"label": r.name, "kind": 3, "detail": "rule"}));
        }
        if let Some(id) = &msg.id {
            let _ = write_message(out, &response(id.clone(), serde_json::json!(items)));
        }
    }

    /// 跳转：光标处的标识符 → 声明位置。
    fn on_definition(&self, msg: &Message, out: &mut impl Write) {
        let uri = match document_uri(&msg.params) {
            Some(u) => u,
            None => return,
        };
        let text = self.docs.get(&uri).cloned().unwrap_or_default();
        let pos = match position_of(&msg.params) {
            Some(p) => p,
            None => return,
        };
        let ident = match ident_at(&text, pos.0, pos.1) {
            Some(i) => i,
            None => {
                if let Some(id) = &msg.id {
                    let _ = write_message(out, &response(id.clone(), serde_json::Value::Null));
                }
                return;
            }
        };
        let ast =
            crate::parser::Parser::new(crate::lexer::Lexer::new(&text).tokenize()).parse_program();
        // 找声明行
        let mut found_line: Option<usize> = None;
        for t in &ast.types {
            if t.name == ident {
                found_line = Some(t.line);
            }
        }
        for st in &ast.states {
            if st.name == ident {
                found_line = Some(st.line);
            }
        }
        for sc in &ast.schemas {
            if sc.entity == ident {
                found_line = Some(sc.line);
            }
        }
        for r in &ast.rules {
            if r.name == ident {
                found_line = Some(r.line);
            }
        }
        let result = match found_line {
            Some(line) => serde_json::json!({
                "uri": uri,
                "range": {
                    "start": {"line": line.saturating_sub(1), "character": 0},
                    "end": {"line": line.saturating_sub(1), "character": ident.chars().count()},
                }
            }),
            None => serde_json::Value::Null,
        };
        if let Some(id) = &msg.id {
            let _ = write_message(out, &response(id.clone(), result));
        }
    }

    /// 悬停：符号的声明摘要。
    fn on_hover(&self, msg: &Message, out: &mut impl Write) {
        let uri = match document_uri(&msg.params) {
            Some(u) => u,
            None => return,
        };
        let text = self.docs.get(&uri).cloned().unwrap_or_default();
        let pos = match position_of(&msg.params) {
            Some(p) => p,
            None => return,
        };
        let ident = ident_at(&text, pos.0, pos.1).unwrap_or_default();
        let ast =
            crate::parser::Parser::new(crate::lexer::Lexer::new(&text).tokenize()).parse_program();
        let mut md = format!("`{}`", ident);
        for t in &ast.types {
            if t.name == ident {
                md = format!("**type** `{}`", t.name);
            }
        }
        for st in &ast.states {
            if st.name == ident {
                md = format!("**state** `{}`（{} 个变体）", st.name, st.variants.len());
            }
        }
        for r in &ast.rules {
            if r.name == ident {
                let reqs: Vec<String> = r
                    .contract
                    .as_ref()
                    .map(|c| c.requires.iter().map(|q| q.text.clone()).collect())
                    .unwrap_or_default();
                md = format!(
                    "**rule** `{}`

requires: {}",
                    r.name,
                    if reqs.is_empty() {
                        "（无）".to_string()
                    } else {
                        reqs.join(", ")
                    }
                );
            }
        }
        let result = serde_json::json!({
            "contents": {"kind": "markdown", "value": md}
        });
        if let Some(id) = &msg.id {
            let _ = write_message(out, &response(id.clone(), result));
        }
    }

    /// 文档符号：大纲（类型/状态/枚举/schema/rule）。
    fn on_document_symbol(&self, msg: &Message, out: &mut impl Write) {
        let uri = match document_uri(&msg.params) {
            Some(u) => u,
            None => return,
        };
        let text = self.docs.get(&uri).cloned().unwrap_or_default();
        let ast =
            crate::parser::Parser::new(crate::lexer::Lexer::new(&text).tokenize()).parse_program();
        let mut items: Vec<serde_json::Value> = Vec::new();
        let mk = |name: &str, kind: i64, line: usize| {
            let l = line.saturating_sub(1);
            serde_json::json!({
                "name": name,
                "kind": kind,
                "range": {"start": {"line": l, "character": 0}, "end": {"line": l, "character": name.chars().count()}},
                "selectionRange": {"start": {"line": l, "character": 0}, "end": {"line": l, "character": name.chars().count()}},
            })
        };
        for t in &ast.types {
            items.push(mk(&t.name, 5, t.line));
        }
        for st in &ast.states {
            items.push(mk(&st.name, 10, st.line));
        }
        for e in &ast.enums {
            items.push(mk(&e.name, 10, e.line));
        }
        for sc in &ast.schemas {
            items.push(mk(&sc.entity, 23, sc.line));
        }
        for r in &ast.rules {
            items.push(mk(&r.name, 12, r.line));
        }
        if let Some(id) = &msg.id {
            let _ = write_message(out, &response(id.clone(), serde_json::json!(items)));
        }
    }
}

/// 诊断 → LSP Diagnostic（range 截断到行尾，绝不越界）。
fn diagnostic_to_lsp(d: &Diagnostic, text: &str) -> serde_json::Value {
    let lines: Vec<&str> = text.lines().collect();
    let line_idx = d.line.saturating_sub(1).min(lines.len().saturating_sub(1));
    let line_len = lines.get(line_idx).map(|l| l.chars().count()).unwrap_or(0);
    let start = 0usize;
    let end = line_len;
    serde_json::json!({
        "range": {
            "start": {"line": line_idx, "character": start},
            "end": {"line": line_idx, "character": end},
        },
        "severity": if d.severity == crate::diagnostic::Severity::Error { 1 } else { 2 },
        "code": d.code,
        "source": "hengc",
        "message": format!("[{}] {}: {}", d.code, d.rule, d.message),
    })
}

/// 从 params 里取文档 URI。
fn document_uri(params: &serde_json::Value) -> Option<String> {
    params
        .get("textDocument")
        .and_then(|t| t.get("uri"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string())
}

/// 从 params 里取光标位置（0 起的 line, character）。
fn position_of(params: &serde_json::Value) -> Option<(usize, usize)> {
    let p = params.get("position")?;
    let line = p.get("line")?.as_u64()? as usize;
    let ch = p.get("character")?.as_u64()? as usize;
    Some((line, ch))
}

/// 把 `file:///path` 转成本地路径。
pub fn uri_to_path(uri: &str) -> PathBuf {
    let stripped = uri.strip_prefix("file://").unwrap_or(uri);
    PathBuf::from(stripped)
}

/// 文档里光标处的标识符（`line`/`character` 都是 0 起）。
pub fn ident_at(text: &str, line: usize, character: usize) -> Option<String> {
    let l = text.lines().nth(line)?;
    let chars: Vec<char> = l.chars().collect();
    let mut start = character.min(chars.len());
    // 找到标识符的起点。
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let mut end = start;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    if start == end {
        return None;
    }
    Some(chars[start..end].iter().collect())
}
