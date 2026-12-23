//! `service` 块的静态检查：路由声明必须与 rule、类型、错误枚举一致。
//!
//! 一次检查必须看到**全部** rule 与类型声明，因此它工作在合并后的 HIR 上，
//! 而不是单个文件的 AST 上。

use std::collections::{HashMap, HashSet};

use crate::ast::BindingSource;
use crate::diagnostic::codes;
use crate::diagnostic::Diagnostic;
use crate::hir::{HirProgram, HirRoute, HirTypeKind};
use crate::project::EntryMode;

/// 合法的 HTTP 方法。
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// 检查 `service` 块（默认入口模式，不产生 W110）。
pub fn check_service(hir: &HirProgram) -> Vec<Diagnostic> {
    check_service_with_project(hir, EntryMode::Auto)
}

/// 检查 `service` 块；`entry` 用于判断 W110（入口是 demo 时服务不会启动）。
pub fn check_service_with_project(hir: &HirProgram, entry: EntryMode) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    // rule 名 → 已被几条路由引用。
    let mut routed: HashMap<String, usize> = HashMap::new();

    for service in &hir.services {
        let mut seen_routes: HashSet<(String, String)> = HashSet::new();
        for route in &service.routes {
            check_route(hir, route, &mut seen_routes, &mut routed, &mut diags);
        }
    }

    if entry == EntryMode::Demo && !hir.services.is_empty() {
        for service in &hir.services {
            diags.push(Diagnostic::warn(
                codes::W110_SERVICE_ENTRY_IS_DEMO,
                "service",
                service.routes.first().map(|r| r.line).unwrap_or(0),
                "工程的入口模式是 demo，HTTP 服务不会启动；改用 entry = \"auto\" 或 \"custom\"",
            ));
        }
    }

    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));
    diags
}

/// 读取一组 `.heng` 文件，合并成 HIR 后做 `service` 检查。
///
/// 没有 `service` 块时直接返回空诊断（不额外解析文件）。
pub fn check_service_files(
    files: &[std::path::PathBuf],
    entry: Option<EntryMode>,
) -> Vec<Diagnostic> {
    let mut contents: Vec<(std::path::PathBuf, String)> = Vec::new();
    let mut has_service = false;
    for f in files {
        let text = match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(_) => continue,
        };
        if text.contains("service") {
            has_service = true;
        }
        contents.push((f.clone(), text));
    }
    if !has_service {
        return Vec::new();
    }
    let mut hir = HirProgram::default();
    for (_, text) in &contents {
        let ast =
            crate::parser::Parser::new(crate::lexer::Lexer::new(text).tokenize()).parse_program();
        let h = crate::hir::build_hir(&ast);
        hir.types.extend(h.types);
        hir.schemas.extend(h.schemas);
        hir.states.extend(h.states);
        hir.enums.extend(h.enums);
        hir.rules.extend(h.rules);
        hir.services.extend(h.services);
    }
    check_service_with_project(&hir, entry.unwrap_or(EntryMode::Auto))
}

/// 收集 rule 里真正会用到的错误变体（`Err(E.X)` / `raise E.X`）。
///
/// E607 只要求这些变体有状态码映射：枚举里声明但 rule 不会返回的变体不必映射。
fn used_error_variants(rule: &crate::hir::HirRule) -> HashSet<String> {
    let mut out = HashSet::new();
    for stmt in &rule.body {
        collect_stmt_variants(stmt, &mut out);
    }
    out
}

/// 语句里的错误变体。
fn collect_stmt_variants(stmt: &crate::expr::Stmt, out: &mut HashSet<String>) {
    use crate::expr::Stmt;
    match stmt {
        Stmt::Let { init, .. } => collect_expr_variants(init, out),
        Stmt::Expr { expr, .. } => collect_expr_variants(expr, out),
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                collect_expr_variants(v, out);
            }
        }
        Stmt::Raise { error, .. } => add_variant(error, out),
        Stmt::Transaction { body, on_abort, .. } => {
            for s in body {
                collect_stmt_variants(s, out);
            }
            if let Some(b) = on_abort {
                for s in &b.stmts {
                    collect_stmt_variants(s, out);
                }
            }
        }
        Stmt::While { cond, body, .. } => {
            collect_expr_variants(cond, out);
            for s in body {
                collect_stmt_variants(s, out);
            }
        }
        Stmt::For { iter, body, .. } => {
            collect_expr_variants(iter, out);
            for s in body {
                collect_stmt_variants(s, out);
            }
        }
        Stmt::Assign { value, .. } => collect_expr_variants(value, out),
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

/// 表达式里的错误变体。
fn collect_expr_variants(expr: &crate::expr::Expr, out: &mut HashSet<String>) {
    use crate::expr::{Arg, Expr, MatchBody, OrHandler};
    match expr {
        Expr::Call { callee, args } => {
            // `Err(E.X)`：错误变体在实参里（`Err` 解析成路径或标识符）。
            if is_err_callee(callee) {
                for a in args {
                    if let Arg::Positional(e) = a {
                        add_variant(e, out);
                    }
                }
            }
            collect_expr_variants(callee, out);
            for a in args {
                match a {
                    Arg::Positional(e) => collect_expr_variants(e, out),
                    Arg::Named { value, .. } => collect_expr_variants(value, out),
                }
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_expr_variants(receiver, out);
            for a in args {
                match a {
                    Arg::Positional(e) => collect_expr_variants(e, out),
                    Arg::Named { value, .. } => collect_expr_variants(value, out),
                }
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            collect_expr_variants(lhs, out);
            collect_expr_variants(rhs, out);
        }
        Expr::Unary { operand, .. } => collect_expr_variants(operand, out),
        Expr::Match { scrutinee, arms } => {
            collect_expr_variants(scrutinee, out);
            for arm in arms {
                match &arm.body {
                    MatchBody::Expr(e) => collect_expr_variants(e, out),
                    MatchBody::Stmt(s) => collect_stmt_variants(s, out),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_expr_variants(cond, out);
            collect_expr_variants(then_branch, out);
            if let Some(e) = else_branch {
                collect_expr_variants(e, out);
            }
        }
        Expr::Block { stmts } => {
            for s in stmts {
                collect_stmt_variants(s, out);
            }
        }
        Expr::Or { expr, handler } => {
            collect_expr_variants(expr, out);
            match handler {
                OrHandler::Raise { error } => add_variant(error, out),
                OrHandler::Block(b) => {
                    for s in &b.stmts {
                        collect_stmt_variants(s, out);
                    }
                }
            }
        }
        _ => {}
    }
}

/// 判断表达式是不是 `Err` 构造器。
fn is_err_callee(expr: &crate::expr::Expr) -> bool {
    match expr {
        crate::expr::Expr::Ident(name) => name == "Err",
        crate::expr::Expr::Path { segments } => segments.len() == 1 && segments[0] == "Err",
        _ => false,
    }
}

/// 把 `E.X` 这样的路径记成变体 `X`。
fn add_variant(expr: &crate::expr::Expr, out: &mut HashSet<String>) {
    if let Some(segs) = expr.path() {
        if let Some(last) = segs.last() {
            out.insert(last.clone());
        }
    }
}

/// 检查一条路由。
fn check_route(
    hir: &HirProgram,
    route: &HirRoute,
    seen_routes: &mut HashSet<(String, String)>,
    routed: &mut HashMap<String, usize>,
    diags: &mut Vec<Diagnostic>,
) {
    let rule_name = if route.rule.is_empty() {
        "service".to_string()
    } else {
        route.rule.clone()
    };

    // E602：方法与路径模板。
    if !METHODS.contains(&route.method.as_str()) {
        diags.push(Diagnostic::error(
            codes::E602_INVALID_ROUTE,
            rule_name.clone(),
            route.line,
            format!(
                "未知 HTTP 方法 '{}'（支持 GET / POST / PUT / PATCH / DELETE）",
                route.method
            ),
        ));
    }
    if let Some(msg) = path_problem(&route.path) {
        diags.push(Diagnostic::error(
            codes::E602_INVALID_ROUTE,
            rule_name.clone(),
            route.line,
            msg,
        ));
    }

    // E605：同一 service 内重复的 METHOD + path。
    let key = (route.method.clone(), route.path.clone());
    if !seen_routes.insert(key) {
        diags.push(Diagnostic::error(
            codes::E605_DUPLICATE_ROUTE,
            rule_name.clone(),
            route.line,
            format!("路由 '{} {}' 重复声明", route.method, route.path),
        ));
    }

    // E604：rule 必须存在。
    let rule = match hir.rules.iter().find(|r| r.name == route.rule) {
        Some(r) => r,
        None => {
            diags.push(Diagnostic::error(
                codes::E604_UNKNOWN_RULE,
                rule_name.clone(),
                route.line,
                format!("路由引用了不存在的 rule '{}'", route.rule),
            ));
            return;
        }
    };

    // E606：一条 rule 至多被一条路由引用。
    let counter = routed.entry(route.rule.clone()).or_insert(0);
    *counter += 1;
    if *counter > 1 {
        diags.push(Diagnostic::error(
            codes::E606_RULE_ROUTED_TWICE,
            rule_name.clone(),
            route.line,
            format!(
                "rule '{}' 被多条路由引用（一条 rule 至多一条路由）",
                route.rule
            ),
        ));
    }

    // E603 / E610：参数绑定。
    check_bindings(hir, route, rule, diags);

    // 返回类型 → 错误枚举。
    let (ok_type, err_type) = split_result(rule.return_type.as_deref());
    let _ = ok_type;
    match err_type {
        Some(err) => {
            // E608：状态码必须在允许集合内。
            for m in &route.errors {
                if !valid_status(m.status) {
                    diags.push(Diagnostic::error(
                        codes::E608_INVALID_STATUS,
                        rule_name.clone(),
                        route.line,
                        format!(
                            "状态码 {} 非法（允许 200 / 201 / 204 / 4xx / 5xx）",
                            m.status
                        ),
                    ));
                }
            }
            // E607：rule 实际会返回的错误变体都要有映射。
            if let Some(enum_decl) = hir.enums.iter().find(|e| e.name == err) {
                let mapped: HashSet<&str> =
                    route.errors.iter().map(|m| m.variant.as_str()).collect();
                let used = used_error_variants(rule);
                for variant in &enum_decl.variants {
                    if !used.contains(variant.as_str()) {
                        // 这个变体 rule 不会返回，映射可有可无。
                        continue;
                    }
                    if !mapped.contains(variant.as_str()) {
                        diags.push(Diagnostic::error(
                            codes::E607_ERROR_VARIANT_UNMAPPED,
                            rule_name.clone(),
                            route.line,
                            format!(
                                "错误变体 '{}' 没有状态码映射；补一行 \"error {} -> <状态码>;\"",
                                variant, variant
                            ),
                        ));
                    }
                }
                for m in &route.errors {
                    if !enum_decl.variants.iter().any(|v| v == &m.variant) {
                        diags.push(Diagnostic::error(
                            codes::E607_ERROR_VARIANT_UNMAPPED,
                            rule_name.clone(),
                            route.line,
                            format!("错误映射 '{}' 不在枚举 '{}' 的变体里", m.variant, err),
                        ));
                    }
                }
            }
        }
        None => {
            // E609：非 Result 返回的 rule 不能有错误映射。
            if !route.errors.is_empty() {
                diags.push(Diagnostic::error(
                    codes::E609_ERROR_MAPPING_ON_NON_RESULT,
                    rule_name.clone(),
                    route.line,
                    format!(
                        "rule '{}' 不是 Result 返回，不能声明错误状态码映射",
                        route.rule
                    ),
                ));
            }
        }
    }
}

/// 检查参数绑定。
fn check_bindings(
    hir: &HirProgram,
    route: &HirRoute,
    rule: &crate::hir::HirRule,
    diags: &mut Vec<Diagnostic>,
) {
    let rule_name = if route.rule.is_empty() {
        "service".to_string()
    } else {
        route.rule.clone()
    };
    // 参数名 → 出现过的来源。
    let mut sources: HashMap<String, Vec<BindingSource>> = HashMap::new();
    for placeholder in &route.path_params {
        sources
            .entry(placeholder.clone())
            .or_default()
            .push(BindingSource::Path);
    }
    for b in &route.bindings {
        sources.entry(b.name.clone()).or_default().push(b.source);
    }

    // 路径占位符必须对应 rule 参数。
    for placeholder in &route.path_params {
        if !rule.params.iter().any(|p| &p.name == placeholder) {
            diags.push(Diagnostic::error(
                codes::E603_PARAM_BINDING_INVALID,
                rule_name.clone(),
                route.line,
                format!(
                    "路径占位符 '{}' 不是 rule '{}' 的参数",
                    placeholder, route.rule
                ),
            ));
        }
    }

    // 显式绑定必须对应 rule 参数，且类型一致。
    for b in &route.bindings {
        match rule.params.iter().find(|p| p.name == b.name) {
            None => {
                diags.push(Diagnostic::error(
                    codes::E603_PARAM_BINDING_INVALID,
                    rule_name.clone(),
                    route.line,
                    format!("绑定的参数 '{}' 不是 rule '{}' 的参数", b.name, route.rule),
                ));
            }
            Some(p) => {
                if p.ty != b.ty {
                    diags.push(Diagnostic::error(
                        codes::E603_PARAM_BINDING_INVALID,
                        rule_name.clone(),
                        route.line,
                        format!(
                            "参数 '{}' 的绑定类型 '{}' 与 rule 声明的类型 '{}' 不一致",
                            b.name, b.ty, p.ty
                        ),
                    ));
                }
            }
        }
        // 路径绑定必须在路径模板里有同名占位符。
        if b.source == BindingSource::Path && !route.path_params.contains(&b.name) {
            diags.push(Diagnostic::error(
                codes::E603_PARAM_BINDING_INVALID,
                rule_name.clone(),
                route.line,
                format!(
                    "路径绑定 '{}' 在路径 '{}' 里没有对应占位符 {{{}}}",
                    b.name, route.path, b.name
                ),
            ));
        }
    }

    // 每个 rule 参数都要有且只有一个来源。
    for p in &rule.params {
        let list = sources.get(&p.name);
        match list {
            None => {
                diags.push(Diagnostic::error(
                    codes::E603_PARAM_BINDING_INVALID,
                    rule_name.clone(),
                    route.line,
                    format!(
                        "rule 参数 '{}' 没有绑定来源；补一行 \"{} {}: {};\" 或在路径里写 {{{}}}",
                        p.name,
                        source_word(BindingSource::Path),
                        p.name,
                        p.ty,
                        p.name
                    ),
                ));
            }
            Some(list) => {
                let distinct: HashSet<BindingSource> = list.iter().copied().collect();
                if distinct.len() > 1 {
                    diags.push(Diagnostic::error(
                        codes::E603_PARAM_BINDING_INVALID,
                        rule_name.clone(),
                        route.line,
                        format!("参数 '{}' 被绑定到多个来源", p.name),
                    ));
                }
            }
        }
    }

    // E610：参数类型必须能从 HTTP 输入绑定。
    for p in &rule.params {
        if !bindable_type(hir, &p.ty) {
            diags.push(Diagnostic::error(
                codes::E610_PARAM_TYPE_NOT_BINDABLE,
                rule_name.clone(),
                route.line,
                format!(
                    "参数 '{}' 的类型 '{}' 不能从 HTTP 输入绑定（支持标量 / Id<T> / 枚举 / Option<上述>）",
                    p.name, p.ty
                ),
            ));
        }
    }
}

/// 绑定来源对应的关键字。
fn source_word(source: BindingSource) -> &'static str {
    match source {
        BindingSource::Path => "path",
        BindingSource::Query => "query",
        BindingSource::Body => "body",
    }
}

/// 类型能否从 HTTP 输入绑定。
fn bindable_type(hir: &HirProgram, ty: &str) -> bool {
    let t = ty.trim();
    if let Some(inner) = t.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
        return bindable_type(hir, inner.trim());
    }
    if t.starts_with("Id<") {
        return true;
    }
    if let Some(decl) = hir.types.iter().find(|x| x.name == t) {
        return match &decl.kind {
            HirTypeKind::Alias { target } => bindable_type(hir, target),
            HirTypeKind::Int { .. } | HirTypeKind::Decimal { .. } | HirTypeKind::Id { .. } => true,
        };
    }
    if matches!(
        t,
        "Int" | "UInt" | "Decimal" | "Text" | "Bool" | "String" | "Timestamp" | "Duration"
    ) {
        return true;
    }
    hir.enums.iter().any(|e| e.name == t)
}

/// 状态码是否在允许集合内。
fn valid_status(status: u16) -> bool {
    matches!(status, 200 | 201 | 204) || (400..=599).contains(&status)
}

/// 拆分 `Result<Ok, Err>`；不是 Result 时返回 `(None, None)`。
fn split_result(return_type: Option<&str>) -> (Option<String>, Option<String>) {
    let text = match return_type {
        Some(t) => t.trim(),
        None => return (None, None),
    };
    let inner = match text
        .strip_prefix("Result<")
        .and_then(|s| s.strip_suffix('>'))
    {
        Some(i) => i,
        None => return (None, None),
    };
    let mut depth = 0usize;
    let mut split_at = None;
    for (i, ch) in inner.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                split_at = Some(i);
                break;
            }
            _ => {}
        }
    }
    match split_at {
        Some(i) => (
            Some(inner[..i].trim().to_string()),
            Some(inner[i + 1..].trim().to_string()),
        ),
        None => (None, None),
    }
}

/// 路径模板的问题（`None` 表示合法）。
fn path_problem(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return Some(format!("路径 '{}' 必须以 '/' 开头", path));
    }
    for (i, seg) in path.split('/').enumerate() {
        if i == 0 {
            continue;
        }
        if seg.is_empty() {
            return Some(format!("路径 '{}' 有空段", path));
        }
        if seg.starts_with('{') {
            if !seg.ends_with('}') || seg.len() < 3 {
                return Some(format!("路径 '{}' 的占位符写法不合法", path));
            }
            let name = &seg[1..seg.len() - 1];
            if !is_ident(name) {
                return Some(format!("路径 '{}' 的占位符名 '{}' 不合法", path, name));
            }
        } else if seg.contains('{') || seg.contains('}') {
            return Some(format!("路径 '{}' 的占位符写法不合法", path));
        }
    }
    None
}

/// 是否是合法标识符。
fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_result_return_type() {
        assert_eq!(
            split_result(Some("Result<Int, MyErr>")),
            (Some("Int".to_string()), Some("MyErr".to_string()))
        );
        assert_eq!(split_result(Some("Int")), (None, None));
        assert_eq!(split_result(None), (None, None));
    }

    #[test]
    fn accepts_valid_paths() {
        assert!(path_problem("/orders").is_none());
        assert!(path_problem("/orders/{order_id}").is_none());
        assert!(path_problem("orders").is_some());
        assert!(path_problem("/orders//x").is_some());
        assert!(path_problem("/orders/{1bad}").is_some());
    }

    #[test]
    fn status_allowlist() {
        assert!(valid_status(200));
        assert!(valid_status(409));
        assert!(valid_status(500));
        assert!(!valid_status(999));
        assert!(!valid_status(302));
    }
}
