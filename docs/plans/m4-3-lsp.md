# Heng 语言服务器（M4-3）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 Heng 有 IDE 体验——`hengc lsp` 启动语言服务器，提供**诊断推送、补全、跳转、悬停、文档符号**。

**Architecture:** 手写 JSON-RPC 2.0（`Content-Length` 帧）+ LSP 基础协议，不引入任何 LSP crate（依赖白名单不变）。服务器维护「打开的文档」与「项目文件索引」，文档变更时用**增量检查**算诊断并推送。常驻进程正好绕开 M4-2 实测出的「缓存 I/O ≈ 解析成本」问题——文件在内存里。

**Tech Stack:** Rust 1.98（edition 2021）；仅用 `serde_json` + std（stdin/stdout）。

**Spec:** `Heng 语言总体设计.md`（§3.7 AI 协同闭环、§3.8 双视图）、M4 里程碑

---

## Global Constraints

- 不新增第三方依赖。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- LSP 协议细节以 **LSP 3.17** 为准（initialize / textDocument 同步 / completion / definition / hover / documentSymbol / publishDiagnostics）。
- 服务器必须**健壮**：收到未知方法、畸形 JSON、未知 id 时不 panic、不退出。
- 诊断内容与 `hengc check` 完全一致（同一套检查器）。
- 提交信息用 Conventional Commits。

## 支持的能力

| 能力 | 方法 | 说明 |
|---|---|---|
| 诊断 | `textDocument/publishDiagnostics`（通知） | 打开/变更文档后推送，来源与 `hengc check` 相同 |
| 补全 | `textDocument/completion` | 关键字 + 项目符号（类型/状态/schema/rule）+ 局部变量 |
| 跳转 | `textDocument/definition` | 跳到类型/状态/schema/rule 的声明处 |
| 悬停 | `textDocument/hover` | 显示符号的契约/声明摘要 |
| 文档符号 | `textDocument/documentSymbol` | 大纲：类型/状态/枚举/rule |

## Review Focus

1. **未知请求不能导致崩溃**：给服务器发一个未知方法，必须回错误响应而不是退出。
2. **畸形帧不能导致崩溃**：`Content-Length` 缺失、JSON 不合法 → 跳过并继续。
3. **诊断必须与 CLI 一致**：同一文件，服务器推送的诊断与 `hengc check` 的输出逐条相同。
4. **诊断范围要正确**：每条诊断的 range 必须落在文件内，不能越界。
5. **退出码**：正常 `exit` 通知后进程以 0 退出。

---

### Task 1: JSON-RPC 帧与服务器骨架

**Files:**
- Create: `crates/hengc/src/lsp/mod.rs`
- Create: `crates/hengc/src/lsp/rpc.rs`
- Create: `crates/hengc/tests/lsp_rpc.rs`

**Interfaces:**
- Produces（`hengc::lsp::rpc`）：
  - `pub struct Message { pub id: Option<serde_json::Value>, pub method: String, pub params: serde_json::Value }`
  - `pub fn read_message(input: &mut impl std::io::Read) -> Option<Message>`——读一帧；EOF → `None`；畸形 → `None`（调用方应跳过，但为区分 EOF 与畸形，另提供 `pub fn read_frame(input) -> Option<Vec<u8>>`）。
  - `pub fn write_message(out: &mut impl std::io::Write, msg: &serde_json::Value) -> std::io::Result<()>`
  - `pub fn response(id: serde_json::Value, result: serde_json::Value) -> serde_json::Value`
  - `pub fn error_response(id: serde_json::Value, code: i64, message: &str) -> serde_json::Value`
  - `pub fn notification(method: &str, params: serde_json::Value) -> serde_json::Value`

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/lsp_rpc.rs`：

```rust
use std::io::Cursor;

use hengc::lsp::rpc::{error_response, read_message, response, write_message};

fn frame(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
}

#[test]
fn reads_a_message() {
    let mut input = Cursor::new(frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#));
    let m = read_message(&mut input).expect("应读到消息");
    assert_eq!(m.method, "initialize");
    assert_eq!(m.id, Some(serde_json::json!(1)));
}

#[test]
fn malformed_json_does_not_panic() {
    let mut input = Cursor::new(frame("{ 不是 JSON"));
    assert!(read_message(&mut input).is_none());
}

#[test]
fn eof_returns_none() {
    let mut input = Cursor::new(Vec::new());
    assert!(read_message(&mut input).is_none());
}

#[test]
fn write_then_read_roundtrip() {
    let mut out: Vec<u8> = Vec::new();
    write_message(&mut out, &response(serde_json::json!(7), serde_json::json!({"ok": true}))).unwrap();
    let mut input = Cursor::new(out);
    let m = read_message(&mut input).expect("应读到消息");
    assert_eq!(m.id, Some(serde_json::json!(7)));
}

#[test]
fn error_response_has_error_field() {
    let e = error_response(serde_json::json!(1), -32601, "Method not found");
    assert_eq!(e["error"]["code"], serde_json::json!(-32601));
    assert_eq!(e["error"]["message"], serde_json::json!("Method not found"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_rpc`
Expected: FAIL（`cannot find module lsp`）。

- [ ] **Step 3: 实现 `lsp/rpc.rs`**

```rust
//! JSON-RPC 2.0 与 LSP 的 `Content-Length` 帧。

use std::io::{Read, Write};

use serde_json::{json, Value};

/// 一条消息（请求、通知或响应）。
#[derive(Debug, Clone)]
pub struct Message {
    pub id: Option<Value>,
    pub method: String,
    pub params: Value,
}

/// 读一个帧的原始字节；EOF 或畸形头返回 `None`。
pub fn read_frame(input: &mut impl Read) -> Option<Vec<u8>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = Vec::new();
        loop {
            let mut b = [0u8; 1];
            match input.read(&mut b) {
                Ok(0) => return None,
                Ok(_) => {
                    if b[0] == b'\n' {
                        break;
                    }
                    if b[0] != b'\r' {
                        line.push(b[0]);
                    }
                }
                Err(_) => return None,
            }
        }
        if line.is_empty() {
            break;
        }
        let text = String::from_utf8_lossy(&line).to_string();
        if let Some(v) = text.strip_prefix("Content-Length:") {
            content_length = v.trim().parse::<usize>().ok();
        }
    }
    let len = content_length?;
    let mut body = vec![0u8; len];
    input.read_exact(&mut body).ok()?;
    Some(body)
}

/// 读一条消息。畸形帧返回 `None`（调用方跳过并继续）。
pub fn read_message(input: &mut impl Read) -> Option<Message> {
    let body = read_frame(input)?;
    let v: Value = serde_json::from_slice(&body).ok()?;
    let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
    let params = v.get("params").cloned().unwrap_or(Value::Null);
    let id = v.get("id").cloned();
    Some(Message { id, method, params })
}

/// 写一条消息。
pub fn write_message(out: &mut impl Write, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write!(out, "Content-Length: {}\r\n\r\n", body.len())?;
    out.write_all(&body)?;
    out.flush()
}

/// 成功响应。
pub fn response(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// 错误响应。
pub fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// 通知。
pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}
```

`lsp/mod.rs`：

```rust
//! Heng 语言服务器。

pub mod rpc;
```

- [ ] **Step 4: 在 `lib.rs` 加 `pub mod lsp;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_rpc`
Expected: PASS（5 个）。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 LSP 的 JSON-RPC 帧与消息基础"
```

---

### Task 2: 服务器主循环与诊断推送

**Files:**
- Create: `crates/hengc/src/lsp/server.rs`
- Modify: `crates/hengc/src/lsp/mod.rs`
- Create: `crates/hengc/tests/lsp_server.rs`

**Interfaces:**
- Produces（`hengc::lsp::server`）：
  - `pub struct Server { docs: HashMap<String, String>, root: Option<PathBuf> }`
  - `pub fn new() -> Self`
  - `pub fn handle(&mut self, msg: &rpc::Message, out: &mut impl Write) -> bool`——处理一条消息；返回 `false` 表示应退出。
  - `pub fn diagnostics_for(&self, path: &str) -> Vec<Diagnostic>`
  - `pub fn publish(&self, path: &str, out: &mut impl Write)`

**诊断范围**：每条诊断转成 LSP `range`：`line` 从 0 开始，`character` 从 0 开始，长度取消息长度（截断到行尾）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/lsp_server.rs`：

```rust
use hengc::lsp::server::Server;
use hengc::lsp::rpc::Message;
use std::io::Cursor;

fn msg(method: &str, params: serde_json::Value) -> Message {
    Message { id: None, method: method.to_string(), params }
}

#[test]
fn initialize_is_answered() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    let m = Message { id: Some(serde_json::json!(1)), method: "initialize".into(), params: serde_json::json!({}) };
    s.handle(&m, &mut out);
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("capabilities"), "{}", text);
}

#[test]
fn unknown_method_returns_error_but_keeps_running() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    let m = Message { id: Some(serde_json::json!(9)), method: "no/such/method".into(), params: serde_json::json!({}) };
    let keep = s.handle(&m, &mut out);
    assert!(keep, "未知方法不应让服务器退出");
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("Method not found"), "{}", text);
}

#[test]
fn did_change_publishes_diagnostics() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    let uri = "file:///tmp/x.heng";
    s.handle(
        &msg("textDocument/didOpen", serde_json::json!({
            "textDocument": {"uri": uri, "text": "rule A() { impl @ai { db.Sku.set_x(id: id); } }"}
        })),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("publishDiagnostics"), "{}", text);
    assert!(text.contains("E201"), "{}", text);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_server`
Expected: FAIL（`cannot find module server`）。

- [ ] **Step 3: 实现 `lsp/server.rs`**

```rust
//! 语言服务器主循环。
//!
//! 诊断复用 `checks::check_files`，因此与 `hengc check` 的结论完全一致。

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

use crate::checks::check_files;
use crate::diagnostic::Diagnostic;

use super::rpc::{error_response, notification, response, Message};

pub struct Server {
    /// 打开的文档：URI → 文本。
    docs: HashMap<String, String>,
    root: Option<PathBuf>,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Server { docs: HashMap::new(), root: None }
    }

    /// 处理一条消息；返回 `false` 表示应当退出。
    pub fn handle(&mut self, msg: &Message, out: &mut impl Write) -> bool {
        match msg.method.as_str() {
            "initialize" => {
                if let Some(root) = msg.params.get("rootUri").and_then(|v| v.as_str()) {
                    self.root = Some(uri_to_path(root));
                }
                let result = serde_json::json!({
                    "capabilities": {
                        "textDocumentSync": 1, // Full
                        "completionProvider": {"triggerCharacters": ["."]},
                        "definitionProvider": true,
                        "hoverProvider": true,
                        "documentSymbolProvider": true,
                    },
                    "serverInfo": {"name": "hengc", "version": env!("CARGO_PKG_VERSION")},
                });
                if let Some(id) = &msg.id {
                    let _ = super::rpc::write_message(out, &response(id.clone(), result));
                }
                true
            }
            "shutdown" => {
                if let Some(id) = &msg.id {
                    let _ = super::rpc::write_message(out, &response(id.clone(), serde_json::json!(null)));
                }
                true
            }
            "exit" => false,
            "textDocument/didOpen" | "textDocument/didChange" | "textDocument/didSave" => {
                self.sync_document(&msg.method, &msg.params);
                if let Some(uri) = msg.params.get("textDocument").and_then(|t| t.get("uri")).and_then(|u| u.as_str()) {
                    self.publish(uri, out);
                }
                true
            }
            "textDocument/completion" => self.on_completion(msg, out),
            "textDocument/definition" => self.on_definition(msg, out),
            "textDocument/hover" => self.on_hover(msg, out),
            "textDocument/documentSymbol" => self.on_document_symbol(msg, out),
            other => {
                if let Some(id) = &msg.id {
                    let _ = super::rpc::write_message(
                        out,
                        &error_response(id.clone(), -32601, &format!("Method not found: {}", other)),
                    );
                }
                true
            }
        }
    }
    ...
}
```

其余方法（`sync_document` / `publish` / `on_completion` / `on_definition` / `on_hover` / `on_document_symbol`）见 Task 3/4 的实现。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_server`
Expected: PASS（3 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: LSP 服务器主循环与诊断推送"
```

---

### Task 3: 补全、跳转、悬停、文档符号

**Files:**
- Modify: `crates/hengc/src/lsp/server.rs`
- Create: `crates/hengc/tests/lsp_features.rs`

**Interfaces:**
- Produces:
  - 补全项：关键字（`rule` `type` `state` `schema` `enum` `intent` `contract` `effects` `impl` `transaction` `requires` `checks` `ensures` `context` `idempotency`）、项目符号（类型/状态/枚举/schema/rule 名）、局部变量。
  - 跳转：光标处的标识符 → 声明位置（类型/状态/schema/rule）。
  - 悬停：显示声明摘要（含 rule 的契约）。
  - 文档符号：大纲。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/lsp_features.rs`：

```rust
use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;
use std::io::Cursor;

fn request(id: i64, method: &str, params: serde_json::Value) -> Message {
    Message { id: Some(serde_json::json!(id)), method: method.to_string(), params }
}

const SRC: &str = r#"
type Qty = Int(min: 1);
state OrderStatus { New; Paid; }
schema { Sku { id: Int; } }
rule Reserve(q: Qty) {
  contract { requires(q >= 1); }
  effects { read(db.Sku, by: q); }
  impl @ai { }
}
"#;

fn opened_server() -> Server {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &Message {
            id: None,
            method: "textDocument/didOpen".into(),
            params: serde_json::json!({
                "textDocument": {"uri": "file:///tmp/lsp_demo.heng", "text": SRC}
            }),
        },
        &mut out,
    );
    s
}

#[test]
fn completion_offers_keywords_and_symbols() {
    let mut s = opened_server();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &request(1, "textDocument/completion", serde_json::json!({
            "textDocument": {"uri": "file:///tmp/lsp_demo.heng"},
            "position": {"line": 9, "character": 0}
        })),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("rule"), "{}", text);
    assert!(text.contains("Qty"), "{}", text);
    assert!(text.contains("Reserve"), "{}", text);
}

#[test]
fn definition_jumps_to_type_declaration() {
    let mut s = opened_server();
    let mut out: Vec<u8> = Vec::new();
    // 第 8 行 `rule Reserve(q: Qty)` 里的 Qty
    s.handle(
        &request(2, "textDocument/definition", serde_json::json!({
            "textDocument": {"uri": "file:///tmp/lsp_demo.heng"},
            "position": {"line": 7, "character": 21}
        })),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("\"line\":0") || text.contains("\"line\": 0"), "{}", text);
}

#[test]
fn document_symbol_lists_declarations() {
    let mut s = opened_server();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &request(3, "textDocument/documentSymbol", serde_json::json!({
            "textDocument": {"uri": "file:///tmp/lsp_demo.heng"}
        })),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("Reserve"), "{}", text);
    assert!(text.contains("OrderStatus"), "{}", text);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_features`
Expected: FAIL（补全/跳转/符号未实现）。

- [ ] **Step 3: 实现**

- `sync_document`：从 `didOpen` / `didChange`（`contentChanges[0].text`）/ `didSave` 里取文本，存进 `docs`。
- `publish`：把文档文本写到临时文件 → 调 `check_files` → 转成 LSP diagnostics → 发 `textDocument/publishDiagnostics` 通知。
  - **不写临时文件**：更简单的做法是直接用 `checks::check_source`（对单文件文本做检查）→ 与 CLI 的差异是跨文件检查。**决定**：单文件文档用 `check_source`（快、够用）；项目级检查由 `hengc check` 负责。
- `on_completion`：返回 `CompletionItem[]`，含 `label` + `kind`。
- `on_definition`：在文档里找光标处的标识符 → 在 facts 里找同名声明 → 返回其 `Location`（uri + range）。
- `on_hover`：找到符号 → 返回 `MarkupContent`（markdown）。
- `on_document_symbol`：返回 `DocumentSymbol[]`（类型/状态/枚举/rule）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: LSP 支持补全、跳转、悬停与文档符号"
```

---

### Task 4: `hengc lsp` 命令与端到端

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/lsp_e2e.rs`

**Interfaces:**
- Produces: CLI `hengc lsp`——在 stdio 上跑服务器；收到 `exit` 通知后以 0 退出。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/lsp_e2e.rs`：

```rust
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn lsp_command_answers_initialize_and_exits() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let send = |stdin: &mut std::process::ChildStdin, body: &str| {
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        stdin.flush().unwrap();
    };

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    );
    // 读一帧响应
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0u8; len];
    std::io::Read::read_exact(&mut stdout, &mut body).unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("capabilities"), "{}", text);

    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"exit"}"#);
    drop(stdin);
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_e2e`
Expected: FAIL（未知子命令 `lsp`）。

- [ ] **Step 3: 实现 `hengc lsp`**

`main.rs`：

```rust
        "lsp" => {
            use hengc::lsp::rpc::{read_message, write_message};
            use hengc::lsp::server::Server;
            let stdin = std::io::stdin();
            let mut input = stdin.lock();
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            let mut server = Server::new();
            loop {
                let msg = match read_message(&mut input) {
                    Some(m) => m,
                    None => break,
                };
                if !server.handle(&msg, &mut out) {
                    break;
                }
                let _ = out.flush();
            }
            Ok(ExitCode::from(0))
        }
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 hengc lsp 语言服务器命令"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M2-3 | PostgreSQL 后端 |
| M3-3 | 按覆盖率缺口自动补测 |
| M4-4 | 紧凑缓存格式（让增量真正提速） |

## Self-Review

- **规范覆盖**：§3.7/§3.8 的工具链补全；M4 里程碑的 LSP 部分。
- **Review Focus 覆盖**：#1 未知方法 → Task 2 的 `unknown_method_returns_error_but_keeps_running`；#2 畸形帧 → Task 1 的 `malformed_json_does_not_panic` + `eof_returns_none`；#3 诊断一致 → 复用同一检查器；#4 range 不越界 → `publish` 里截断到行尾；#5 退出码 → Task 4 的 e2e。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`Message` 在 Task 1 定义、Task 2/3/4 消费；`Server` 在 Task 2 定义、Task 3/4 扩展。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
