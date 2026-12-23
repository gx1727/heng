//! 模块与可见性检查（E801–E805、W120）。
//!
//! 一个 `.heng` 文件 = 一个模块（模块名 = 文件名 stem）；`pub` 导出顶层声明；
//! `import <模块>;` 把该模块的 `pub` 声明引入当前文件的未限定命名空间。
//!
//! 本模块是**独立**的检查：既有的 `E101` / `E201` / `E5xx` 逻辑一行不动，
//! 这里只回答「这个名字在你这个模块里可见吗」。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};
use crate::expr::{Arg, Expr, MatchBody, OrHandler, Stmt};

/// 一个待检查的模块单元。
pub struct ModuleUnit {
    /// 模块名（文件名 stem）。
    pub name: String,
    /// `import x;` 的模块名（按出现顺序）。
    pub imports: Vec<String>,
    pub ast: ProgramAst,
}

/// 内建类型词：不是模块声明，不参与可见性判定。
const BUILTIN_TYPES: [&str; 14] = [
    "Int",
    "UInt",
    "Decimal",
    "Text",
    "Bool",
    "String",
    "Bytes",
    "Timestamp",
    "Duration",
    "Option",
    "Result",
    "List",
    "Map",
    "Id",
];

/// 读一组 `.heng` 文件做模块可见性检查。
///
/// **不做快速路径**：边界是无条件强制的——哪怕项目里一个 `pub` / `import` 都没写，
/// 跨文件引用也照样要报 `E802` / `E803`。
pub fn check_module_files(files: &[PathBuf]) -> Vec<Diagnostic> {
    let mut texts: Vec<(String, String)> = Vec::new();
    for f in files {
        if let Ok(text) = std::fs::read_to_string(f) {
            texts.push((file_stem(f), text));
        }
    }
    let units: Vec<ModuleUnit> = texts
        .iter()
        .map(|(name, text)| {
            let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(text).tokenize())
                .parse_program();
            ModuleUnit {
                name: name.clone(),
                imports: ast.imports.iter().map(|i| i.name.clone()).collect(),
                ast,
            }
        })
        .collect();
    check_modules(&units)
}

/// 文件名 → 模块名（stem）。
fn file_stem(path: &std::path::Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 一个声明的可见性信息。
#[derive(Debug, Clone)]
struct DeclInfo {
    is_pub: bool,
    kind: &'static str,
    line: usize,
}

/// 收集出来的一个引用。
#[derive(Debug, Clone)]
struct RefSite {
    name: String,
    line: usize,
}

/// 对一个模块（`ModuleUnit`）的模块级视图。
struct ModView {
    decls: HashMap<String, DeclInfo>,
    imports: Vec<(String, usize)>,
    refs: Vec<RefSite>,
}

/// 纯函数：对一组模块做可见性检查。
pub fn check_modules(units: &[ModuleUnit]) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();

    // ---- 1. 构造各模块的声明表与引用表 ----
    let mut views: Vec<ModView> = Vec::new();
    for u in units {
        views.push(ModView {
            decls: collect_decls(&u.ast),
            imports: u
                .ast
                .imports
                .iter()
                .map(|i| (i.name.clone(), i.line))
                .collect(),
            refs: collect_refs(&u.ast),
        });
    }

    // ---- 2. 模块表：模块名 → 下标（同 stem 重名 → E805） ----
    let mut module_index: HashMap<String, usize> = HashMap::new();
    let mut duplicate_modules: Vec<(usize, usize)> = Vec::new(); // (后者下标, 前者下标)
    for (i, u) in units.iter().enumerate() {
        if let Some(&prev) = module_index.get(&u.name) {
            duplicate_modules.push((i, prev));
            continue;
        }
        module_index.insert(u.name.clone(), i);
    }
    for (i, prev) in &duplicate_modules {
        diags.push(Diagnostic::error(
            codes::E805_DUPLICATE_MODULE,
            &units[*i].name,
            1,
            format!(
                "模块名 '{}' 被多个文件占用（与另一个文件的 stem 相同）；把其中一个改名",
                units[*i].name
            ),
        ));
        let _ = prev;
    }

    // ---- 3. 名字 → [(模块下标, DeclInfo)] ----
    let mut name_owners: HashMap<String, Vec<(usize, DeclInfo)>> = HashMap::new();
    for (i, v) in views.iter().enumerate() {
        for (name, info) in &v.decls {
            name_owners
                .entry(name.clone())
                .or_default()
                .push((i, info.clone()));
        }
    }

    // ---- 4. 逐模块检查 ----
    for (i, v) in views.iter().enumerate() {
        let module_name = &units[i].name;

        // E801 / E805（重复 import）：逐个 import 检查。
        let mut import_seen: HashSet<String> = HashSet::new();
        let mut resolved_imports: Vec<(String, usize)> = Vec::new();
        for (imp, line) in &v.imports {
            if !import_seen.insert(imp.clone()) {
                diags.push(Diagnostic::error(
                    codes::E805_DUPLICATE_MODULE,
                    module_name,
                    *line,
                    format!("模块 '{}' 被 import 了两次；删掉重复的那行", imp),
                ));
                continue;
            }
            if module_index.contains_key(imp) {
                resolved_imports.push((imp.clone(), *line));
            } else {
                diags.push(Diagnostic::error(
                    codes::E801_UNKNOWN_MODULE,
                    module_name,
                    *line,
                    format!("找不到模块 '{}'；检查文件名或把它加入 [sources].files", imp),
                ));
            }
        }

        // 引用集合去重（保留首次出现的行号）。
        let mut seen_refs: HashSet<String> = HashSet::new();
        let mut used_from_modules: HashSet<String> = HashSet::new();
        let mut reported: HashSet<(String, String)> = HashSet::new(); // (code, name)

        for site in &v.refs {
            if !seen_refs.insert(site.name.clone()) {
                continue;
            }
            let name = &site.name;
            let owners = match name_owners.get(name) {
                Some(o) => o,
                None => continue, // 未在任何模块声明：交给既有检查（E503 等）
            };
            let foreign: Vec<&(usize, DeclInfo)> =
                owners.iter().filter(|(idx, _)| *idx != i).collect();
            if foreign.is_empty() {
                // 本模块自己声明的名字：本地直接用合法。
                continue;
            }

            // 本模块也声明了同名 → 与导入的导出名冲突（若确实导入了别的模块）。
            let local_decl = v.decls.contains_key(name);

            // 哪些别模块声明了这个名字？
            let mut pub_owners: Vec<&str> = Vec::new();
            let mut private_owners: Vec<(&str, &'static str, usize)> = Vec::new();
            for (idx, info) in &foreign {
                let owner_name = units[*idx].name.as_str();
                if info.is_pub {
                    pub_owners.push(owner_name);
                } else {
                    private_owners.push((owner_name, info.kind, info.line));
                }
            }

            // 本模块 import 了哪些声明该名字的模块？
            let imported_owners: Vec<&str> = pub_owners
                .iter()
                .copied()
                .filter(|m| resolved_imports.iter().any(|(imp, _)| imp == m))
                .collect();
            let imported_private: Vec<&str> = private_owners
                .iter()
                .map(|(m, _, _)| *m)
                .filter(|m| resolved_imports.iter().any(|(imp, _)| imp == m))
                .collect();

            if let Some(m) = imported_owners.first() {
                used_from_modules.insert((*m).to_string());
            }
            for m in &imported_private {
                used_from_modules.insert(m.to_string());
            }

            // 冲突：本地同名 + 有导入导出同名；或导入了多个导出同名的模块。
            let conflict = (local_decl && !imported_owners.is_empty()) || imported_owners.len() > 1;
            if conflict {
                if reported.insert(("E804".to_string(), name.clone())) {
                    diags.push(Diagnostic::error(
                        codes::E804_IMPORT_CONFLICT,
                        module_name,
                        site.line,
                        format!(
                            "名字 '{}' 在当前模块有多个来源（本地声明 / 多个 import）；只保留一个",
                            name
                        ),
                    ));
                }
                continue;
            }

            if imported_owners.len() == 1 {
                continue; // 合法：导入了导出该名字的模块
            }
            // 走到这里：没有"已导入的 pub 声明"可用。
            if !private_owners.is_empty() {
                if reported.insert(("E802".to_string(), name.clone())) {
                    let (owner, kind, decl_line) = private_owners[0];
                    diags.push(Diagnostic::error(
                        codes::E802_PRIVATE_ACCESS,
                        module_name,
                        site.line,
                        format!(
                            "名字 '{}'（{}，声明于模块 '{}' 第 {} 行）没有 pub，不能跨模块引用；给声明加 pub，或留在本模块内",
                            name, kind, owner, decl_line
                        ),
                    ));
                }
                continue;
            }
            // 全是 pub 但没 import。
            if reported.insert(("E803".to_string(), name.clone())) {
                let owner = pub_owners[0];
                diags.push(Diagnostic::error(
                    codes::E803_MISSING_IMPORT,
                    module_name,
                    site.line,
                    format!(
                        "名字 '{}' 来自模块 '{}' 但本文件没有导入它；在文件顶部补一行 \"import {};\"",
                        name, owner, owner
                    ),
                ));
            }
        }

        // W120：导入了模块却没用它的任何导出名。
        for (imp, line) in &resolved_imports {
            let Some(&owner_idx) = module_index.get(imp) else {
                continue;
            };
            if used_from_modules.contains(imp) {
                continue;
            }
            let has_export = views[owner_idx].decls.values().any(|d| d.is_pub);
            if has_export {
                diags.push(Diagnostic::warn(
                    codes::W120_UNUSED_IMPORT,
                    module_name,
                    *line,
                    format!(
                        "导入了模块 '{}' 但没有用到它的任何导出名；删掉该 import",
                        imp
                    ),
                ));
            }
        }
    }

    // ---- 5. 稳定排序 ----
    diags.sort_by(|a, b| {
        a.line
            .cmp(&b.line)
            .then(a.code.cmp(b.code))
            .then(a.rule.cmp(&b.rule))
    });
    diags
}

/// 收集一个模块的声明表（名字 → 可见性 + 种类）。
fn collect_decls(ast: &ProgramAst) -> HashMap<String, DeclInfo> {
    let mut out = HashMap::new();
    for t in &ast.types {
        out.insert(
            t.name.clone(),
            DeclInfo {
                is_pub: t.is_pub,
                kind: "type",
                line: t.line,
            },
        );
    }
    for e in &ast.enums {
        out.insert(
            e.name.clone(),
            DeclInfo {
                is_pub: e.is_pub,
                kind: "enum",
                line: e.line,
            },
        );
    }
    for s in &ast.states {
        out.insert(
            s.name.clone(),
            DeclInfo {
                is_pub: s.is_pub,
                kind: "state",
                line: s.line,
            },
        );
    }
    for s in &ast.schemas {
        out.insert(
            s.entity.clone(),
            DeclInfo {
                is_pub: s.is_pub,
                kind: "schema",
                line: s.line,
            },
        );
    }
    for r in &ast.rules {
        out.insert(
            r.name.clone(),
            DeclInfo {
                is_pub: r.is_pub,
                kind: "rule",
                line: r.line,
            },
        );
    }
    for f in &ast.functions {
        out.insert(
            f.name.clone(),
            DeclInfo {
                is_pub: f.is_pub,
                kind: "function",
                line: f.line,
            },
        );
    }
    out
}

/// 收集一个模块里被引用到的全局名字。
fn collect_refs(ast: &ProgramAst) -> Vec<RefSite> {
    let mut out: Vec<RefSite> = Vec::new();

    for t in &ast.types {
        match &t.kind {
            crate::ast::TypeKind::Alias { target } => type_names(target, t.line, &mut out),
            crate::ast::TypeKind::Id { entity } => {
                out.push(RefSite {
                    name: entity.clone(),
                    line: t.line,
                });
            }
            _ => {}
        }
    }
    for s in &ast.schemas {
        for f in &s.fields {
            type_names(&f.ty, f.line, &mut out);
        }
    }
    for r in &ast.rules {
        for p in &r.params {
            type_names(&p.ty, p.line, &mut out);
        }
        if let Some(rt) = &r.return_type {
            type_names(rt, r.line, &mut out);
        }
        for c in &r.context_bindings {
            if let Some(entity) = &c.entity {
                out.push(RefSite {
                    name: entity.clone(),
                    line: c.line,
                });
            }
        }
        for e in &r.effects {
            if let Some(entity) = e.target.strip_prefix("db.") {
                out.push(RefSite {
                    name: entity.to_string(),
                    line: e.line,
                });
            }
        }
        // impl 体里的 db 实体与表达式引用。
        for call in crate::checks::extract::collect_db_calls(&r.impl_body) {
            out.push(RefSite {
                name: call.entity,
                line: call.line,
            });
        }
        stmt_refs(&r.impl_body, &mut out);
    }
    for f in &ast.functions {
        for p in &f.params {
            type_names(&p.ty, p.line, &mut out);
        }
        if let Some(rt) = &f.return_type {
            type_names(rt, f.line, &mut out);
        }
        for call in crate::checks::extract::collect_db_calls(&f.impl_body) {
            out.push(RefSite {
                name: call.entity,
                line: call.line,
            });
        }
        stmt_refs(&f.impl_body, &mut out);
    }
    for s in &ast.services {
        for route in &s.routes {
            if !route.rule.is_empty() {
                out.push(RefSite {
                    name: route.rule.clone(),
                    line: route.line,
                });
            }
            for b in &route.bindings {
                type_names(&b.ty, route.line, &mut out);
            }
        }
    }
    out
}

/// 从类型文本里收集名字（丢弃内建类型词）。
fn type_names(text: &str, line: usize, out: &mut Vec<RefSite>) {
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<RefSite>| {
        if !cur.is_empty() {
            if !BUILTIN_TYPES.contains(&cur.as_str()) {
                out.push(RefSite {
                    name: cur.clone(),
                    line,
                });
            }
            cur.clear();
        }
    };
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            cur.push(ch);
        } else {
            flush(&mut cur, out);
        }
    }
    flush(&mut cur, out);
}

/// 语句里的引用（类型注解 + 表达式）。
fn stmt_refs(stmts: &[Stmt], out: &mut Vec<RefSite>) {
    for s in stmts {
        match s {
            Stmt::Let { ty, init, line, .. } => {
                if let Some(t) = ty {
                    type_names(t, *line, out);
                }
                expr_refs(init, *line, out);
            }
            Stmt::Expr { expr, line } => expr_refs(expr, *line, out),
            Stmt::Return {
                value: Some(v),
                line,
            } => expr_refs(v, *line, out),
            Stmt::Raise { error, line } => expr_refs(error, *line, out),
            Stmt::Assign { value, line, .. } => expr_refs(value, *line, out),
            Stmt::Transaction {
                body,
                on_abort,
                line,
                ..
            } => {
                let _ = line;
                stmt_refs(body, out);
                if let Some(b) = on_abort {
                    stmt_refs(&b.stmts, out);
                }
            }
            Stmt::While {
                cond, body, line, ..
            } => {
                expr_refs(cond, *line, out);
                stmt_refs(body, out);
            }
            Stmt::For {
                iter, body, line, ..
            } => {
                expr_refs(iter, *line, out);
                stmt_refs(body, out);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Return { value: None, .. } => {}
        }
    }
}

/// 表达式里的引用：路径首段 + 单段调用名。
fn expr_refs(expr: &Expr, line: usize, out: &mut Vec<RefSite>) {
    match expr {
        Expr::Path { segments } => {
            if let Some(first) = segments.first() {
                out.push(RefSite {
                    name: first.clone(),
                    line,
                });
            }
        }
        Expr::Call { callee, args } => {
            match &**callee {
                Expr::Ident(name) => out.push(RefSite {
                    name: name.clone(),
                    line,
                }),
                Expr::Path { segments } if segments.len() == 1 => out.push(RefSite {
                    name: segments[0].clone(),
                    line,
                }),
                _ => {}
            }
            expr_refs(callee, line, out);
            for a in args {
                match a {
                    Arg::Positional(e) => expr_refs(e, line, out),
                    Arg::Named { value, .. } => expr_refs(value, line, out),
                }
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            expr_refs(receiver, line, out);
            for a in args {
                match a {
                    Arg::Positional(e) => expr_refs(e, line, out),
                    Arg::Named { value, .. } => expr_refs(value, line, out),
                }
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            expr_refs(lhs, line, out);
            expr_refs(rhs, line, out);
        }
        Expr::Unary { operand, .. } => expr_refs(operand, line, out),
        Expr::Field { base, .. } => expr_refs(base, line, out),
        Expr::Match { scrutinee, arms } => {
            expr_refs(scrutinee, line, out);
            for arm in arms {
                match &arm.body {
                    MatchBody::Expr(e) => expr_refs(e, line, out),
                    MatchBody::Stmt(s) => stmt_refs(std::slice::from_ref(s), out),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_refs(cond, line, out);
            expr_refs(then_branch, line, out);
            if let Some(e) = else_branch {
                expr_refs(e, line, out);
            }
        }
        Expr::Block { stmts } => stmt_refs(stmts, out),
        Expr::Or { expr, handler } => {
            expr_refs(expr, line, out);
            match handler {
                OrHandler::Raise { error } => expr_refs(error, line, out),
                OrHandler::Block(b) => stmt_refs(&b.stmts, out),
            }
        }
        Expr::Range { start, end } => {
            expr_refs(start, line, out);
            expr_refs(end, line, out);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_names_skip_builtins_and_keep_entities() {
        let mut out = Vec::new();
        type_names("Result<Option<Id<Sku>>, OrderError>", 1, &mut out);
        let names: Vec<&str> = out.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["Sku", "OrderError"]);
    }
}
