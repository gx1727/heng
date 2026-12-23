//! `function` 的纯度检查与循环控制检查（E701–E704）。
//!
//! - `E701_IMPURE_FUNCTION`：function 的 impl 里出现 `db.*` / `outbox` / `transaction`。
//! - `E702_FUNCTION_CALLS_RULE`：function 体内调用了某条 rule（需要看到全部 rule → 合并 HIR）。
//! - `E703_FUNCTION_HAS_EFFECTS`：function 声明了 `effects` / `context` / `idempotency` 块或 `contract.checks`。
//! - `E704_LOOP_CONTROL_OUTSIDE_LOOP`：`break` / `continue` 出现在循环体之外。

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};
use crate::expr::{Arg, Expr, MatchBody, OrHandler, Stmt};
use crate::hir::HirProgram;

/// 单文件 AST 即可判定的 function 纯度检查（E701、E703）。
pub fn check_function_purity(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for f in &ast.functions {
        // E703：effects / context / idempotency 块，以及 contract.checks。
        if f.has_effects || f.has_context || f.has_idempotency {
            let mut blocks: Vec<&str> = Vec::new();
            if f.has_effects {
                blocks.push("effects");
            }
            if f.has_context {
                blocks.push("context");
            }
            if f.has_idempotency {
                blocks.push("idempotency");
            }
            diags.push(Diagnostic::error(
                codes::E703_FUNCTION_HAS_EFFECTS,
                &f.name,
                f.line,
                format!(
                    "function '{}' 声明了 {} 块；它们只属于 rule，function 是纯计算单元",
                    f.name,
                    blocks.join(" / ")
                ),
            ));
        }
        let has_checks = f
            .contract
            .as_ref()
            .map(|c| !c.checks.is_empty())
            .unwrap_or(false);
        if has_checks {
            diags.push(Diagnostic::error(
                codes::E703_FUNCTION_HAS_EFFECTS,
                &f.name,
                f.line,
                format!(
                    "function '{}' 里不能写 contract.checks（没有状态快照）；改用 requires / ensures",
                    f.name
                ),
            ));
        }

        // E701：db / outbox / transaction。
        let db_calls = crate::checks::extract::collect_db_calls(&f.impl_body);
        for call in &db_calls {
            diags.push(Diagnostic::error(
                codes::E701_IMPURE_FUNCTION,
                &f.name,
                call.line,
                format!(
                    "function '{}' 里出现 db.{}.{}（副作用）；把读写移到 rule，function 只做纯计算",
                    f.name, call.entity, call.method
                ),
            ));
        }
        let outbox_calls = crate::checks::extract::collect_outbox_calls(&f.impl_body);
        for call in &outbox_calls {
            diags.push(Diagnostic::error(
                codes::E701_IMPURE_FUNCTION,
                &f.name,
                call.line,
                format!(
                    "function '{}' 里出现 outbox.enqueue(event.{})（副作用）；把事件入队移到 rule",
                    f.name, call.event_name
                ),
            ));
        }
        for stmt in &f.impl_body {
            if let Some(line) = first_transaction_line(stmt) {
                diags.push(Diagnostic::error(
                    codes::E701_IMPURE_FUNCTION,
                    &f.name,
                    line,
                    format!(
                        "function '{}' 里出现 transaction 块；事务只属于 rule",
                        f.name
                    ),
                ));
                break;
            }
        }
    }
}

/// 查找语句（含嵌套）里的第一个 `transaction` 块的行号。
fn first_transaction_line(stmt: &Stmt) -> Option<usize> {
    match stmt {
        Stmt::Transaction { line, .. } => Some(*line),
        Stmt::While { body, .. } | Stmt::For { body, .. } => {
            body.iter().find_map(first_transaction_line)
        }
        _ => None,
    }
}

/// 循环控制检查：`break` / `continue` 必须出现在循环体内（E704）。
pub fn check_loops(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for r in &ast.rules {
        walk_loop_control(&r.impl_body, false, &r.name, diags);
    }
    for f in &ast.functions {
        walk_loop_control(&f.impl_body, false, &f.name, diags);
    }
}

/// 递归检查语句里的 break / continue 是否在循环体内。
fn walk_loop_control(stmts: &[Stmt], in_loop: bool, owner: &str, diags: &mut Vec<Diagnostic>) {
    for stmt in stmts {
        match stmt {
            Stmt::Break { line } | Stmt::Continue { line } => {
                if !in_loop {
                    let kw = if matches!(stmt, Stmt::Break { .. }) {
                        "break"
                    } else {
                        "continue"
                    };
                    diags.push(Diagnostic::error(
                        codes::E704_LOOP_CONTROL_OUTSIDE_LOOP,
                        owner,
                        *line,
                        format!("'{}' 只能出现在 while / for 循环体内", kw),
                    ));
                }
            }
            Stmt::While { cond, body, .. } => {
                walk_loop_control_expr(cond, in_loop, owner, diags);
                walk_loop_control(body, true, owner, diags);
            }
            Stmt::For { iter, body, .. } => {
                walk_loop_control_expr(iter, in_loop, owner, diags);
                walk_loop_control(body, true, owner, diags);
            }
            Stmt::Transaction { body, on_abort, .. } => {
                walk_loop_control(body, in_loop, owner, diags);
                if let Some(b) = on_abort {
                    walk_loop_control(&b.stmts, in_loop, owner, diags);
                }
            }
            Stmt::Let { init, .. } => walk_loop_control_expr(init, in_loop, owner, diags),
            Stmt::Expr { expr, .. } => walk_loop_control_expr(expr, in_loop, owner, diags),
            Stmt::Return { value: Some(v), .. } => walk_loop_control_expr(v, in_loop, owner, diags),
            Stmt::Raise { error, .. } => walk_loop_control_expr(error, in_loop, owner, diags),
            Stmt::Assign { value, .. } => walk_loop_control_expr(value, in_loop, owner, diags),
            Stmt::Return { value: None, .. } => {}
        }
    }
}

/// 表达式里嵌套块的循环控制检查。
fn walk_loop_control_expr(expr: &Expr, in_loop: bool, owner: &str, diags: &mut Vec<Diagnostic>) {
    match expr {
        Expr::Block { stmts } => walk_loop_control(stmts, in_loop, owner, diags),
        Expr::Match { scrutinee, arms } => {
            walk_loop_control_expr(scrutinee, in_loop, owner, diags);
            for arm in arms {
                match &arm.body {
                    MatchBody::Expr(e) => walk_loop_control_expr(e, in_loop, owner, diags),
                    MatchBody::Stmt(s) => {
                        walk_loop_control(std::slice::from_ref(s), in_loop, owner, diags)
                    }
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            walk_loop_control_expr(cond, in_loop, owner, diags);
            walk_loop_control_expr(then_branch, in_loop, owner, diags);
            if let Some(e) = else_branch {
                walk_loop_control_expr(e, in_loop, owner, diags);
            }
        }
        Expr::Or { expr, handler } => {
            walk_loop_control_expr(expr, in_loop, owner, diags);
            match handler {
                OrHandler::Block(b) => walk_loop_control(&b.stmts, in_loop, owner, diags),
                OrHandler::Raise { error } => walk_loop_control_expr(error, in_loop, owner, diags),
            }
        }
        Expr::Call { callee, args } => {
            walk_loop_control_expr(callee, in_loop, owner, diags);
            for a in args {
                match a {
                    Arg::Positional(e) => walk_loop_control_expr(e, in_loop, owner, diags),
                    Arg::Named { value, .. } => {
                        walk_loop_control_expr(value, in_loop, owner, diags)
                    }
                }
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            walk_loop_control_expr(receiver, in_loop, owner, diags);
            for a in args {
                match a {
                    Arg::Positional(e) => walk_loop_control_expr(e, in_loop, owner, diags),
                    Arg::Named { value, .. } => {
                        walk_loop_control_expr(value, in_loop, owner, diags)
                    }
                }
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            walk_loop_control_expr(lhs, in_loop, owner, diags);
            walk_loop_control_expr(rhs, in_loop, owner, diags);
        }
        Expr::Unary { operand, .. } => walk_loop_control_expr(operand, in_loop, owner, diags),
        Expr::Field { base, .. } => walk_loop_control_expr(base, in_loop, owner, diags),
        Expr::Range { start, end } => {
            walk_loop_control_expr(start, in_loop, owner, diags);
            walk_loop_control_expr(end, in_loop, owner, diags);
        }
        _ => {}
    }
}

/// 需要全部 rule 名的检查（E702）：合并 HIR 上跑。
pub fn check_function_program(hir: &HirProgram) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    let rule_names: std::collections::HashSet<&str> =
        hir.rules.iter().map(|r| r.name.as_str()).collect();
    for f in &hir.functions {
        let mut callees: Vec<(String, usize)> = Vec::new();
        collect_callees_in_stmts(&f.body, &mut callees);
        for (name, _line) in callees {
            if rule_names.contains(name.as_str()) {
                diags.push(Diagnostic::error(
                    codes::E702_FUNCTION_CALLS_RULE,
                    &f.name,
                    f.line,
                    format!(
                        "function '{}' 调用了 rule '{}'；function 不得调 rule，请把逻辑提成 function 或反向调用",
                        f.name, name
                    ),
                ));
            }
        }
    }
    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));
    diags
}

/// 收集语句序列里所有 `Expr::Call` 的 callee 名（含循环体 / 嵌套块）。
fn collect_callees_in_stmts(stmts: &[Stmt], out: &mut Vec<(String, usize)>) {
    for s in stmts {
        match s {
            Stmt::Let { init, .. } => collect_callees_in_expr(init, out),
            Stmt::Expr { expr, .. } => collect_callees_in_expr(expr, out),
            Stmt::Return { value: Some(v), .. } => collect_callees_in_expr(v, out),
            Stmt::Raise { error, .. } => collect_callees_in_expr(error, out),
            Stmt::Assign { value, .. } => collect_callees_in_expr(value, out),
            Stmt::Transaction { body, on_abort, .. } => {
                collect_callees_in_stmts(body, out);
                if let Some(b) = on_abort {
                    collect_callees_in_stmts(&b.stmts, out);
                }
            }
            Stmt::While { cond, body, .. } => {
                collect_callees_in_expr(cond, out);
                collect_callees_in_stmts(body, out);
            }
            Stmt::For { iter, body, .. } => {
                collect_callees_in_expr(iter, out);
                collect_callees_in_stmts(body, out);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Return { value: None, .. } => {}
        }
    }
}

/// 收集表达式里所有 `Expr::Call` 的 callee 名。
fn collect_callees_in_expr(expr: &Expr, out: &mut Vec<(String, usize)>) {
    match expr {
        Expr::Call { callee, args } => {
            if let Some(name) = callee_name(callee) {
                out.push((name, 0));
            }
            collect_callees_in_expr(callee, out);
            for a in args {
                match a {
                    Arg::Positional(e) => collect_callees_in_expr(e, out),
                    Arg::Named { value, .. } => collect_callees_in_expr(value, out),
                }
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_callees_in_expr(receiver, out);
            for a in args {
                match a {
                    Arg::Positional(e) => collect_callees_in_expr(e, out),
                    Arg::Named { value, .. } => collect_callees_in_expr(value, out),
                }
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            collect_callees_in_expr(lhs, out);
            collect_callees_in_expr(rhs, out);
        }
        Expr::Unary { operand, .. } => collect_callees_in_expr(operand, out),
        Expr::Field { base, .. } => collect_callees_in_expr(base, out),
        Expr::Match { scrutinee, arms } => {
            collect_callees_in_expr(scrutinee, out);
            for arm in arms {
                match &arm.body {
                    MatchBody::Expr(e) => collect_callees_in_expr(e, out),
                    MatchBody::Stmt(s) => collect_callees_in_stmts(std::slice::from_ref(s), out),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_callees_in_expr(cond, out);
            collect_callees_in_expr(then_branch, out);
            if let Some(e) = else_branch {
                collect_callees_in_expr(e, out);
            }
        }
        Expr::Block { stmts } => collect_callees_in_stmts(stmts, out),
        Expr::Or { expr, handler } => {
            collect_callees_in_expr(expr, out);
            match handler {
                OrHandler::Raise { error } => collect_callees_in_expr(error, out),
                OrHandler::Block(b) => collect_callees_in_stmts(&b.stmts, out),
            }
        }
        Expr::Range { start, end } => {
            collect_callees_in_expr(start, out);
            collect_callees_in_expr(end, out);
        }
        _ => {}
    }
}

/// 取调用表达式的被调名（`F()` 的 callee 可能解析成 `Ident` 或单段 `Path`）。
fn callee_name(callee: &Expr) -> Option<String> {
    match callee {
        Expr::Ident(name) => Some(name.clone()),
        Expr::Path { segments } if segments.len() == 1 => segments.first().cloned(),
        _ => None,
    }
}

/// 读一组 `.heng` 文件，合并 HIR 后做 E702 检查。
pub fn check_function_files(files: &[std::path::PathBuf]) -> Vec<Diagnostic> {
    if files.is_empty() {
        return Vec::new();
    }
    // 没有 function 声明就直接跳过（避免无谓解析）。
    let mut has_function = false;
    for f in files {
        if let Ok(text) = std::fs::read_to_string(f) {
            if text.contains("function") {
                has_function = true;
                break;
            }
        }
    }
    if !has_function {
        return Vec::new();
    }
    let hir = crate::checks::merged_hir_of_files(files);
    check_function_program(&hir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_transaction_in_loop_body() {
        let stmts: Vec<Stmt> = vec![Stmt::While {
            cond: Expr::BoolLiteral(true),
            body: vec![Stmt::Transaction {
                body: vec![],
                on_abort: None,
                on_abort_param: None,
                line: 7,
            }],
            line: 3,
        }];
        assert_eq!(stmts.iter().find_map(first_transaction_line), Some(7));
    }

    #[test]
    fn no_transaction_returns_none() {
        let stmts: Vec<Stmt> = vec![Stmt::Break { line: 2 }];
        assert_eq!(stmts.iter().find_map(first_transaction_line), None);
    }
}
