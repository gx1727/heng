//! 模块与可见性检查（E801–E806、W120）。
//!
//! 一个 `.heng` 文件 = 一个模块（模块名 = 文件名 stem）；`pub` 导出顶层声明；
//! `import <模块>;` 未限定导入（未限定名 + `模块.X` 限定写法都可用）；
//! `import <模块> as <别名>;` 命名空间式导入（只能 `别名.X`）。
//!
//! 本模块是**独立**的检查：既有的 `E101` / `E201` / `E5xx` 逻辑一行不动，
//! 这里只回答「这个名字在你这个模块里可见吗」。注意它跑在**未归一化**的 AST 上
//! （限定前缀在这里判），HIR / facts 才看裸名。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};
use crate::expr::{Arg, Expr, MatchBody, OrHandler, Stmt};

/// 一个待检查的模块单元。
pub struct ModuleUnit {
    /// 模块名（文件名 stem）。
    pub name: String,
    /// `import <模块>;` 的模块名（按出现顺序）。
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

/// 一条 import（带别名）。
#[derive(Debug, Clone)]
struct ImportInfo {
    module: String,
    alias: Option<String>,
    line: usize,
}

/// 一条 import 绑定（用于 W120 的"用过没"判定）。
struct Binding {
    owner_idx: usize,
    alias: Option<String>,
    line: usize,
}

/// 收集出来的一个引用（带可选的模块限定前缀）。
#[derive(Debug, Clone)]
struct RefSite {
    qualifier: Option<String>,
    name: String,
    line: usize,
}

/// 纯函数：对一组模块做可见性检查。
pub fn check_modules(units: &[ModuleUnit]) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();

    // ---- 1. 各模块的声明表 ----
    let decls: Vec<HashMap<String, DeclInfo>> =
        units.iter().map(|u| collect_decls(&u.ast)).collect();

    // ---- 2. 模块表：模块名 → 下标（同 stem 重名 → E805） ----
    let mut module_index: HashMap<String, usize> = HashMap::new();
    for (i, u) in units.iter().enumerate() {
        if module_index.contains_key(&u.name) {
            diags.push(Diagnostic::error(
                codes::E805_DUPLICATE_MODULE,
                &units[i].name,
                1,
                format!(
                    "模块名 '{}' 被多个文件占用（与另一个文件的 stem 相同）；把其中一个改名",
                    units[i].name
                ),
            ));
            continue;
        }
        module_index.insert(u.name.clone(), i);
    }

    // ---- 3. 名字 → [(模块下标, DeclInfo)] ----
    let mut name_owners: HashMap<String, Vec<(usize, DeclInfo)>> = HashMap::new();
    for (i, d) in decls.iter().enumerate() {
        for (name, info) in d {
            name_owners
                .entry(name.clone())
                .or_default()
                .push((i, info.clone()));
        }
    }

    // ---- 4. 逐模块检查 ----
    for (i, u) in units.iter().enumerate() {
        let module_name = &u.name;
        let imports: Vec<ImportInfo> = u
            .ast
            .imports
            .iter()
            .map(|imp| ImportInfo {
                module: imp.name.clone(),
                alias: imp.alias.clone(),
                line: imp.line,
            })
            .collect();

        // 4a. 解析 import 绑定（E801 未知模块 / E805 绑定冲突）。
        let mut bindings: Vec<Binding> = Vec::new();
        let mut seen_modules: HashSet<String> = HashSet::new();
        let mut seen_aliases: HashSet<String> = HashSet::new();
        let mut module_names_in_file: HashSet<String> =
            imports.iter().map(|im| im.module.clone()).collect();
        for im in &imports {
            if !seen_modules.insert(im.module.clone()) {
                diags.push(Diagnostic::error(
                    codes::E805_DUPLICATE_MODULE,
                    module_name,
                    im.line,
                    format!("模块 '{}' 被 import 了多次；只保留一行", im.module),
                ));
                continue;
            }
            if !module_index.contains_key(&im.module) {
                diags.push(Diagnostic::error(
                    codes::E801_UNKNOWN_MODULE,
                    module_name,
                    im.line,
                    format!(
                        "找不到模块 '{}'；检查文件名或把它加入 [sources].files",
                        im.module
                    ),
                ));
                continue;
            }
            if let Some(alias) = &im.alias {
                // 别名冲突：重名，或与某个 import 的模块名相同。
                if !seen_aliases.insert(alias.clone()) || module_names_in_file.contains(alias) {
                    diags.push(Diagnostic::error(
                        codes::E805_DUPLICATE_MODULE,
                        module_name,
                        im.line,
                        format!(
                            "import 别名 '{}' 冲突（与另一个别名或模块名相同）；换一个别名",
                            alias
                        ),
                    ));
                    continue;
                }
            }
            let owner_idx = module_index[&im.module];
            bindings.push(Binding {
                owner_idx,
                alias: im.alias.clone(),
                line: im.line,
            });
        }
        module_names_in_file.clear();

        // 可用的限定前缀 → 目标模块下标。
        let mut prefix_map: HashMap<String, usize> = HashMap::new();
        let mut named_imports: HashSet<usize> = HashSet::new();
        for b in &bindings {
            match &b.alias {
                None => {
                    prefix_map.insert(units[b.owner_idx].name.clone(), b.owner_idx);
                    named_imports.insert(b.owner_idx);
                }
                Some(a) => {
                    prefix_map.insert(a.clone(), b.owner_idx);
                }
            }
        }

        // 4b. 引用收集（需知道可用的前缀集合，才能区分"限定访问"与"普通字段访问"）。
        let prefix_names: HashSet<String> = prefix_map.keys().cloned().collect();
        let refs = collect_refs(&u.ast, &prefix_names);

        let mut reported: HashSet<(String, String)> = HashSet::new();
        let mut used_bindings: HashSet<usize> = HashSet::new(); // bindings 下标

        for site in &refs {
            if let Some(q) = &site.qualifier {
                // ---- 限定引用 q.X ----
                let Some(&owner_idx) = prefix_map.get(q) else {
                    let key = format!("{}.{}", q, site.name);
                    if reported.insert(("E806".to_string(), key)) {
                        diags.push(Diagnostic::error(
                            codes::E806_UNKNOWN_QUALIFIER,
                            module_name,
                            site.line,
                            format!(
                                "限定前缀 '{}' 不是本文件 import 的模块名或别名；在文件顶部补一行 \"import <模块> as {};\"，或改正前缀",
                                q, q
                            ),
                        ));
                    }
                    continue;
                };
                // 标记对应的 import 绑定被用过。
                for (bi, b) in bindings.iter().enumerate() {
                    if b.owner_idx != owner_idx {
                        continue;
                    }
                    let matches_prefix = match &b.alias {
                        Some(a) => a == q,
                        None => units[owner_idx].name == *q,
                    };
                    if matches_prefix {
                        used_bindings.insert(bi);
                    }
                }
                // 声明可见性：非 pub → E802；不存在于该模块 → 不报（交给既有检查 / Rust 编译器）。
                if let Some(info) = decls[owner_idx].get(&site.name) {
                    if !info.is_pub && reported.insert(("E802".to_string(), site.name.clone())) {
                        diags.push(Diagnostic::error(
                            codes::E802_PRIVATE_ACCESS,
                            module_name,
                            site.line,
                            format!(
                                "名字 '{}'（{}，声明于模块 '{}' 第 {} 行）没有 pub，不能跨模块引用；给声明加 pub，或留在本模块内",
                                site.name,
                                info.kind,
                                units[owner_idx].name,
                                info.line
                            ),
                        ));
                    }
                }
                continue;
            }

            // ---- 未限定引用 X ----
            let owners = match name_owners.get(&site.name) {
                Some(o) => o,
                None => continue,
            };
            let foreign: Vec<&(usize, DeclInfo)> =
                owners.iter().filter(|(idx, _)| *idx != i).collect();
            if foreign.is_empty() {
                continue; // 本地声明
            }
            let local_decl = decls[i].contains_key(&site.name);

            // 只有 `import M;`（alias 为 None）提供未限定名。
            let pub_owners: Vec<(usize, &DeclInfo)> = foreign
                .iter()
                .filter(|(_, info)| info.is_pub)
                .map(|(idx, info)| (*idx, info))
                .collect();
            let private_owners: Vec<(usize, &DeclInfo)> = foreign
                .iter()
                .filter(|(_, info)| !info.is_pub)
                .map(|(idx, info)| (*idx, info))
                .collect();

            let imported_pub: Vec<usize> = pub_owners
                .iter()
                .filter(|(idx, _)| named_imports.contains(idx))
                .map(|(idx, _)| *idx)
                .collect();

            // 冲突：本地同名 + 有未限定导入的导出；或未限定导入了多个导出同名的模块。
            if (local_decl && !imported_pub.is_empty()) || imported_pub.len() > 1 {
                if reported.insert(("E804".to_string(), site.name.clone())) {
                    diags.push(Diagnostic::error(
                        codes::E804_IMPORT_CONFLICT,
                        module_name,
                        site.line,
                        format!(
                            "名字 '{}' 在当前模块有多个来源（本地声明 / 多个 import）；只保留一个，或改用限定写法",
                            site.name
                        ),
                    ));
                }
                continue;
            }

            if imported_pub.len() == 1 {
                // 合法：未限定导入了导出该名字的模块。
                let owner = imported_pub[0];
                for (bi, b) in bindings.iter().enumerate() {
                    if b.owner_idx == owner && b.alias.is_none() {
                        used_bindings.insert(bi);
                    }
                }
                continue;
            }

            // 没有可用的未限定导出来源。
            if !private_owners.is_empty() {
                if reported.insert(("E802".to_string(), site.name.clone())) {
                    let (owner_idx, info) = private_owners[0];
                    diags.push(Diagnostic::error(
                        codes::E802_PRIVATE_ACCESS,
                        module_name,
                        site.line,
                        format!(
                            "名字 '{}'（{}，声明于模块 '{}' 第 {} 行）没有 pub，不能跨模块引用；给声明加 pub，或留在本模块内",
                            site.name, info.kind, units[owner_idx].name, info.line
                        ),
                    ));
                }
                continue;
            }

            // 全是 pub，但本文件没有用它所在的模块做未限定导入。
            if reported.insert(("E803".to_string(), site.name.clone())) {
                let owner_idx = pub_owners[0].0;
                let owner_name = &units[owner_idx].name;
                // 若该模块是被 `as` 别名导入的，给出更具体的提示。
                let hint = bindings
                    .iter()
                    .find(|b| b.owner_idx == owner_idx)
                    .and_then(|b| b.alias.clone())
                    .map(|a| format!("（已用别名 '{}' 导入，可写成 {}.{}）", a, a, site.name))
                    .unwrap_or_default();
                diags.push(Diagnostic::error(
                    codes::E803_MISSING_IMPORT,
                    module_name,
                    site.line,
                    format!(
                        "名字 '{}' 来自模块 '{}' 但本文件没有导入它；在文件顶部补一行 \"import {};\"{}",
                        site.name, owner_name, owner_name, hint
                    ),
                ));
            }
        }

        // 4c. W120：导入了模块却没用它的任何绑定。
        for (bi, b) in bindings.iter().enumerate() {
            if used_bindings.contains(&bi) {
                continue;
            }
            let has_export = decls[b.owner_idx].values().any(|d| d.is_pub);
            if !has_export {
                continue;
            }
            let shown = b
                .alias
                .clone()
                .unwrap_or_else(|| units[b.owner_idx].name.clone());
            diags.push(Diagnostic::warn(
                codes::W120_UNUSED_IMPORT,
                module_name,
                b.line,
                format!(
                    "导入了模块 '{}' 但没有用到它的任何导出名；删掉该 import",
                    shown
                ),
            ));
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

/// 收集一个模块里被引用到的全局名字（带限定前缀；`prefix_names` 是可用前缀集合）。
fn collect_refs(ast: &ProgramAst, prefix_names: &HashSet<String>) -> Vec<RefSite> {
    let mut out: Vec<RefSite> = Vec::new();

    for t in &ast.types {
        match &t.kind {
            crate::ast::TypeKind::Alias { target } => type_names(target, t.line, &mut out),
            crate::ast::TypeKind::Id { entity } => qualified_or_plain(entity, t.line, &mut out),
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
                qualified_or_plain(entity, c.line, &mut out);
            }
        }
        for e in &r.effects {
            if let Some(entity) = e.target.strip_prefix("db.") {
                qualified_or_plain(entity, e.line, &mut out);
            }
        }
        for call in crate::checks::extract::collect_db_calls(&r.impl_body) {
            qualified_or_plain(&call.entity, call.line, &mut out);
        }
        stmt_refs(&r.impl_body, prefix_names, &mut out);
    }
    for f in &ast.functions {
        for p in &f.params {
            type_names(&p.ty, p.line, &mut out);
        }
        if let Some(rt) = &f.return_type {
            type_names(rt, f.line, &mut out);
        }
        for call in crate::checks::extract::collect_db_calls(&f.impl_body) {
            qualified_or_plain(&call.entity, call.line, &mut out);
        }
        stmt_refs(&f.impl_body, prefix_names, &mut out);
    }
    for s in &ast.services {
        for route in &s.routes {
            if !route.rule.is_empty() {
                qualified_or_plain(&route.rule, route.line, &mut out);
            }
            for b in &route.bindings {
                type_names(&b.ty, route.line, &mut out);
            }
        }
    }
    out
}

/// 单个名字（可能带 `m.` 前缀）→ 一个引用。
fn qualified_or_plain(text: &str, line: usize, out: &mut Vec<RefSite>) {
    match text.split_once('.') {
        Some((q, name)) => out.push(RefSite {
            qualifier: Some(q.to_string()),
            name: name.to_string(),
            line,
        }),
        None => out.push(RefSite {
            qualifier: None,
            name: text.to_string(),
            line,
        }),
    }
}

/// 从类型文本里收集名字（丢弃内建类型词；支持 `m.Qty` 限定名）。
fn type_names(text: &str, line: usize, out: &mut Vec<RefSite>) {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            // `m.Qty`：后面是 `.` 且再后面是标识符开头。
            if i + 1 < chars.len()
                && chars[i] == '.'
                && (chars[i + 1].is_alphabetic() || chars[i + 1] == '_')
            {
                i += 1; // 跳过 `.`
                let name_start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let name: String = chars[name_start..i].iter().collect();
                out.push(RefSite {
                    qualifier: Some(ident),
                    name,
                    line,
                });
                continue;
            }
            if !BUILTIN_TYPES.contains(&ident.as_str()) {
                out.push(RefSite {
                    qualifier: None,
                    name: ident,
                    line,
                });
            }
            continue;
        }
        i += 1;
    }
}

/// 语句里的引用（类型注解 + 表达式）。
fn stmt_refs(stmts: &[Stmt], prefixes: &HashSet<String>, out: &mut Vec<RefSite>) {
    for s in stmts {
        match s {
            Stmt::Let { ty, init, line, .. } => {
                if let Some(t) = ty {
                    type_names(t, *line, out);
                }
                expr_refs(init, *line, prefixes, out);
            }
            Stmt::Expr { expr, line } => expr_refs(expr, *line, prefixes, out),
            Stmt::Return {
                value: Some(v),
                line,
            } => expr_refs(v, *line, prefixes, out),
            Stmt::Raise { error, line } => expr_refs(error, *line, prefixes, out),
            Stmt::Assign { value, line, .. } => expr_refs(value, *line, prefixes, out),
            Stmt::Transaction { body, on_abort, .. } => {
                stmt_refs(body, prefixes, out);
                if let Some(b) = on_abort {
                    stmt_refs(&b.stmts, prefixes, out);
                }
            }
            Stmt::While {
                cond, body, line, ..
            } => {
                expr_refs(cond, *line, prefixes, out);
                stmt_refs(body, prefixes, out);
            }
            Stmt::For {
                iter, body, line, ..
            } => {
                expr_refs(iter, *line, prefixes, out);
                stmt_refs(body, prefixes, out);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Return { value: None, .. } => {}
        }
    }
}

/// 表达式里的引用：路径首段 + 单段调用名 + 限定访问（`m.X` / `m.A.B` / `m.F(...)`）。
fn expr_refs(expr: &Expr, line: usize, prefixes: &HashSet<String>, out: &mut Vec<RefSite>) {
    match expr {
        // 限定路径链：`m.OrderStatus.Placed`（Field{Field{Ident(m), T}, V}）或 `m.X`。
        Expr::Field { .. } => {
            if let Some((q, name)) = qualifier_head(expr, prefixes) {
                out.push(RefSite {
                    qualifier: Some(q),
                    name,
                    line,
                });
                // 继续遍历，但不把限定前缀当普通名字。
                return;
            }
            if let Expr::Field { base, .. } = expr {
                expr_refs(base, line, prefixes, out);
            }
        }
        Expr::Path { segments } => {
            if let Some(first) = segments.first() {
                out.push(RefSite {
                    qualifier: None,
                    name: first.clone(),
                    line,
                });
            }
        }
        Expr::Call { callee, args } => {
            match &**callee {
                Expr::Ident(name) => out.push(RefSite {
                    qualifier: None,
                    name: name.clone(),
                    line,
                }),
                Expr::Path { segments } if segments.len() == 1 => out.push(RefSite {
                    qualifier: None,
                    name: segments[0].clone(),
                    line,
                }),
                _ => {}
            }
            expr_refs(callee, line, prefixes, out);
            for a in args {
                match a {
                    Arg::Positional(e) => expr_refs(e, line, prefixes, out),
                    Arg::Named { value, .. } => expr_refs(value, line, prefixes, out),
                }
            }
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            // `m.Doubled(x)` 的形态：receiver 是限定前缀。
            if let Expr::Ident(q) = &**receiver {
                if prefixes.contains(q) && q != "db" && q != "outbox" {
                    out.push(RefSite {
                        qualifier: Some(q.clone()),
                        name: method.clone(),
                        line,
                    });
                    for a in args {
                        match a {
                            Arg::Positional(e) => expr_refs(e, line, prefixes, out),
                            Arg::Named { value, .. } => expr_refs(value, line, prefixes, out),
                        }
                    }
                    return;
                }
            }
            expr_refs(receiver, line, prefixes, out);
            for a in args {
                match a {
                    Arg::Positional(e) => expr_refs(e, line, prefixes, out),
                    Arg::Named { value, .. } => expr_refs(value, line, prefixes, out),
                }
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            expr_refs(lhs, line, prefixes, out);
            expr_refs(rhs, line, prefixes, out);
        }
        Expr::Unary { operand, .. } => expr_refs(operand, line, prefixes, out),
        Expr::Match { scrutinee, arms } => {
            expr_refs(scrutinee, line, prefixes, out);
            for arm in arms {
                match &arm.body {
                    MatchBody::Expr(e) => expr_refs(e, line, prefixes, out),
                    MatchBody::Stmt(s) => stmt_refs(std::slice::from_ref(s), prefixes, out),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_refs(cond, line, prefixes, out);
            expr_refs(then_branch, line, prefixes, out);
            if let Some(e) = else_branch {
                expr_refs(e, line, prefixes, out);
            }
        }
        Expr::Block { stmts } => stmt_refs(stmts, prefixes, out),
        Expr::Or { expr, handler } => {
            expr_refs(expr, line, prefixes, out);
            match handler {
                OrHandler::Raise { error } => expr_refs(error, line, prefixes, out),
                OrHandler::Block(b) => stmt_refs(&b.stmts, prefixes, out),
            }
        }
        Expr::Range { start, end } => {
            expr_refs(start, line, prefixes, out);
            expr_refs(end, line, prefixes, out);
        }
        _ => {}
    }
}

/// 若表达式是"以限定前缀为根的 Field 链"（`m.X` / `m.A.B`），返回 `(前缀, 链上第一段名字)`。
///
/// 只看链上紧跟前缀的第一段（通常是类型/函数名），后续段（如枚举变体）不再算引用。
fn qualifier_head(expr: &Expr, prefixes: &HashSet<String>) -> Option<(String, String)> {
    match expr {
        Expr::Field { base, name } => match &**base {
            Expr::Ident(q) if prefixes.contains(q) => Some((q.clone(), name.clone())),
            other => qualifier_head(other, prefixes),
        },
        _ => None,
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

    #[test]
    fn type_names_extracts_qualified_names() {
        let mut out = Vec::new();
        type_names("Result<m.Money, m.Err>", 1, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].qualifier.as_deref(), Some("m"));
        assert_eq!(out[0].name, "Money");
        assert_eq!(out[1].name, "Err");
    }
}
