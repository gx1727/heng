//! 限定名归一化：把模块限定前缀（`m.Qty` / `m.OrderStatus.Placed` / `m.Doubled(x)`）
//! 剥掉，让 HIR / facts 之后的所有检查器与 codegen 只看到裸名。
//!
//! **边界约定**：AST 层保留限定名（`checks::modules` 要看前缀），
//! HIR 与 facts 层看裸名（归一化在 `hir::build_hir` 与 `facts::facts_of` 里做）。

use std::collections::HashSet;

use crate::ast::ProgramAst;
use crate::expr::{Arg, Expr, MatchBody, OrHandler, Stmt};

/// 本文件的"限定符"集合：import 的模块名 ∪ `as` 别名。
pub fn qualifiers_of(ast: &ProgramAst) -> HashSet<String> {
    let mut out = HashSet::new();
    for imp in &ast.imports {
        out.insert(imp.name.clone());
        if let Some(alias) = &imp.alias {
            out.insert(alias.clone());
        }
    }
    out
}

/// 剥掉类型文本（或契约文本）里的限定前缀：`m.Qty` → `Qty`、`Option<m.Qty>` → `Option<Qty>`。
///
/// 规则：遇到标识符 `q` 且紧接 `.` 且 `q` 在限定集合里 → 丢掉 `q.`；其它原样输出。
pub fn strip_type_qualifiers(text: &str, qualifiers: &HashSet<String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if is_ident_start(c) {
            let start = i;
            while i < chars.len() && is_ident_char(chars[i]) {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            // 后面紧跟 `.`（且 `.` 后是标识符起始）→ 限定前缀。
            if i + 1 < chars.len()
                && chars[i] == '.'
                && is_ident_start(chars[i + 1])
                && qualifiers.contains(&ident)
            {
                i += 1; // 跳过 `.`
                continue;
            }
            out.push_str(&ident);
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 剥掉单个表达式里的限定前缀。
pub fn strip_expr_qualifier(expr: &mut Expr, qualifiers: &HashSet<String>) {
    // 先看整体：以限定符为根的 Field 链（`m.OrderStatus.Placed` / `m.X`）整体替换。
    if let Some(segs) = qualified_path(expr, qualifiers) {
        *expr = match segs.len() {
            1 => Expr::Ident(segs[0].clone()),
            _ => Expr::Path { segments: segs },
        };
        return;
    }
    // 再在子结构上递归。
    match expr {
        Expr::Call { callee, args } => {
            strip_expr_qualifier(callee, qualifiers);
            for a in args {
                strip_arg(a, qualifiers);
            }
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            // `m.Doubled(x)` 的解析形态是 MethodCall{receiver: Ident("m"), method: "Doubled"}。
            if let Expr::Ident(q) = &**receiver {
                if qualifiers.contains(q) && q != "db" && q != "outbox" {
                    let new_args = std::mem::take(args);
                    *expr = Expr::Call {
                        callee: Box::new(Expr::Ident(method.clone())),
                        args: new_args,
                    };
                    strip_expr_qualifier(expr, qualifiers);
                    return;
                }
            }
            strip_expr_qualifier(receiver, qualifiers);
            for a in args {
                strip_arg(a, qualifiers);
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            strip_expr_qualifier(lhs, qualifiers);
            strip_expr_qualifier(rhs, qualifiers);
        }
        Expr::Unary { operand, .. } => strip_expr_qualifier(operand, qualifiers),
        Expr::Field { base, .. } => strip_expr_qualifier(base, qualifiers),
        Expr::Match { scrutinee, arms } => {
            strip_expr_qualifier(scrutinee, qualifiers);
            for arm in arms {
                match &mut arm.body {
                    MatchBody::Expr(e) => strip_expr_qualifier(e, qualifiers),
                    MatchBody::Stmt(s) => strip_stmt_qualifier(s, qualifiers),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            strip_expr_qualifier(cond, qualifiers);
            strip_expr_qualifier(then_branch, qualifiers);
            if let Some(e) = else_branch {
                strip_expr_qualifier(e, qualifiers);
            }
        }
        Expr::Block { stmts } => strip_expr_qualifiers(stmts, qualifiers),
        Expr::Or {
            expr: inner,
            handler,
        } => {
            strip_expr_qualifier(inner, qualifiers);
            match handler {
                OrHandler::Raise { error } => strip_expr_qualifier(error, qualifiers),
                OrHandler::Block(b) => strip_expr_qualifiers(&mut b.stmts, qualifiers),
            }
        }
        Expr::Range { start, end } => {
            strip_expr_qualifier(start, qualifiers);
            strip_expr_qualifier(end, qualifiers);
        }
        _ => {}
    }
}

/// 若表达式是"以限定符为根的 Field 链"，返回去掉限定符后的各段。
fn qualified_path(expr: &Expr, qualifiers: &HashSet<String>) -> Option<Vec<String>> {
    match expr {
        Expr::Field { base, name } => {
            let mut segs = match &**base {
                Expr::Ident(q) if qualifiers.contains(q) => Vec::new(),
                other => qualified_path(other, qualifiers)?,
            };
            segs.push(name.clone());
            Some(segs)
        }
        _ => None,
    }
}

/// 剥掉实参里的限定。
fn strip_arg(arg: &mut Arg, qualifiers: &HashSet<String>) {
    match arg {
        Arg::Positional(e) => strip_expr_qualifier(e, qualifiers),
        Arg::Named { value, .. } => strip_expr_qualifier(value, qualifiers),
    }
}

/// 剥掉语句序列里的限定（类型注解 + 表达式）。
pub fn strip_expr_qualifiers(stmts: &mut [Stmt], qualifiers: &HashSet<String>) {
    for s in stmts.iter_mut() {
        strip_stmt_qualifier(s, qualifiers);
    }
}

/// 剥掉单条语句（含嵌套）里的限定。
pub fn strip_stmt_qualifier(stmt: &mut Stmt, qualifiers: &HashSet<String>) {
    match stmt {
        Stmt::Let { ty, init, .. } => {
            if let Some(t) = ty {
                *t = strip_type_qualifiers(t, qualifiers);
            }
            strip_expr_qualifier(init, qualifiers);
        }
        Stmt::Expr { expr, .. } => strip_expr_qualifier(expr, qualifiers),
        Stmt::Return { value: Some(v), .. } => strip_expr_qualifier(v, qualifiers),
        Stmt::Raise { error, .. } => strip_expr_qualifier(error, qualifiers),
        Stmt::Assign { value, .. } => strip_expr_qualifier(value, qualifiers),
        Stmt::Transaction { body, on_abort, .. } => {
            strip_expr_qualifiers(body, qualifiers);
            if let Some(b) = on_abort {
                strip_expr_qualifiers(&mut b.stmts, qualifiers);
            }
        }
        Stmt::While { cond, body, .. } => {
            strip_expr_qualifier(cond, qualifiers);
            strip_expr_qualifiers(body, qualifiers);
        }
        Stmt::For { iter, body, .. } => {
            strip_expr_qualifier(iter, qualifiers);
            strip_expr_qualifiers(body, qualifiers);
        }
        Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Return { value: None, .. } => {}
    }
}

/// 归一化一份 HIR：类型文本、契约文本、impl 体都剥掉限定前缀。
pub fn normalize_hir(hir: &mut crate::hir::HirProgram, qualifiers: &HashSet<String>) {
    if qualifiers.is_empty() {
        return;
    }
    for t in &mut hir.types {
        match &mut t.kind {
            crate::hir::HirTypeKind::Id { entity } => {
                *entity = strip_type_qualifiers(entity, qualifiers);
            }
            crate::hir::HirTypeKind::Alias { target } => {
                *target = strip_type_qualifiers(target, qualifiers);
            }
            _ => {}
        }
    }
    for s in &mut hir.schemas {
        for f in &mut s.fields {
            f.ty = strip_type_qualifiers(&f.ty, qualifiers);
        }
    }
    for r in &mut hir.rules {
        for p in &mut r.params {
            p.ty = strip_type_qualifiers(&p.ty, qualifiers);
        }
        if let Some(rt) = &mut r.return_type {
            *rt = strip_type_qualifiers(rt, qualifiers);
        }
        strip_contract(&mut r.contract, qualifiers);
        strip_expr_qualifiers(&mut r.body, qualifiers);
    }
    for f in &mut hir.functions {
        for p in &mut f.params {
            p.ty = strip_type_qualifiers(&p.ty, qualifiers);
        }
        if let Some(rt) = &mut f.return_type {
            *rt = strip_type_qualifiers(rt, qualifiers);
        }
        strip_contract(&mut f.contract, qualifiers);
        strip_expr_qualifiers(&mut f.body, qualifiers);
    }
    for svc in &mut hir.services {
        for route in &mut svc.routes {
            route.rule = strip_type_qualifiers(&route.rule, qualifiers);
            for b in &mut route.bindings {
                b.ty = strip_type_qualifiers(&b.ty, qualifiers);
            }
        }
    }
}

/// 剥掉契约文本（requires / checks / ensures）里的限定前缀。
fn strip_contract(contract: &mut crate::hir::HirContract, qualifiers: &HashSet<String>) {
    for req in &mut contract.requires {
        req.text = strip_type_qualifiers(&req.text, qualifiers);
    }
    for check in &mut contract.checks {
        *check = strip_type_qualifiers(check, qualifiers);
    }
    for ens in &mut contract.ensures {
        ens.text = strip_type_qualifiers(&ens.text, qualifiers);
    }
}

/// 归一化一份事实表（facts）里的类型串与 requires 文本。
pub fn normalize_facts(facts: &mut crate::facts::ProgramFacts, qualifiers: &HashSet<String>) {
    if qualifiers.is_empty() {
        return;
    }
    for t in &mut facts.types {
        match &mut t.kind {
            crate::facts::TypeFactKind::Id { entity } => {
                *entity = strip_type_qualifiers(entity, qualifiers);
            }
            crate::facts::TypeFactKind::Alias { target } => {
                *target = strip_type_qualifiers(target, qualifiers);
            }
            _ => {}
        }
    }
    for s in &mut facts.schemas {
        for f in &mut s.fields {
            f.ty = strip_type_qualifiers(&f.ty, qualifiers);
        }
    }
    for r in &mut facts.rules {
        for p in &mut r.params {
            p.ty = strip_type_qualifiers(&p.ty, qualifiers);
        }
        for (text, _, _) in &mut r.requires {
            *text = strip_type_qualifiers(text, qualifiers);
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qs(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn qualifiers_collects_names_and_aliases() {
        let mut ast = ProgramAst::default();
        ast.imports.push(crate::ast::ImportDecl {
            name: "models".into(),
            alias: Some("m".into()),
            line: 1,
        });
        ast.imports.push(crate::ast::ImportDecl {
            name: "rules".into(),
            alias: None,
            line: 2,
        });
        let q = qualifiers_of(&ast);
        assert!(q.contains("models"));
        assert!(q.contains("m"));
        assert!(q.contains("rules"));
    }

    #[test]
    fn keeps_dotted_non_qualifiers() {
        let q = qs(&["m"]);
        assert_eq!(strip_type_qualifiers("Other.Qty", &q), "Other.Qty");
        assert_eq!(strip_type_qualifiers("m.Qty", &q), "Qty");
    }
}
