//! 从 `impl` 体的 AST 中抽取检查所需的信息。
//!
//! 这些信息此前由 token 扫描得到；改为 AST 后，扫描规则更精确
//! （例如 `or raise` 的错误表达式不会被误当成调用实参）。

use crate::ast::{DbWriteCall, OutboxEnqueueCall, TransactionBlock, TransitionCall};
use crate::expr::{Arg, Expr, MatchBody, OrHandler, Stmt};

/// 若表达式形如 `db.<Entity>.<method>(...)`，返回 `(entity, method)`。
pub fn method_of(expr: &Expr) -> Option<(String, String)> {
    match expr {
        Expr::MethodCall {
            receiver, method, ..
        } => match &**receiver {
            Expr::Field { base, name } => match &**base {
                Expr::Ident(root) if root == "db" => Some((name.clone(), method.clone())),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// 收集 `db.<Entity>.<method>(...)` 调用。
pub fn collect_db_calls(body: &[Stmt]) -> Vec<DbWriteCall> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| match stmt {
        Stmt::Expr { expr, line } => collect_db_calls_in(expr, &mut out, *line),
        // `let x = db.Sku.get(..)` 与 `x = db.Sku.get(..)` 同样是副作用调用。
        Stmt::Let { init, line, .. } => collect_db_calls_in(init, &mut out, *line),
        Stmt::Assign { value, line, .. } => collect_db_calls_in(value, &mut out, *line),
        _ => {}
    });
    out
}

/// 收集 `outbox.enqueue(event.<Name>(...))` 调用。
pub fn collect_outbox_calls(body: &[Stmt]) -> Vec<OutboxEnqueueCall> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| match stmt {
        Stmt::Expr { expr, line } => collect_outbox_in(expr, &mut out, *line),
        Stmt::Let { init, line, .. } => collect_outbox_in(init, &mut out, *line),
        Stmt::Assign { value, line, .. } => collect_outbox_in(value, &mut out, *line),
        _ => {}
    });
    out
}

/// 收集 `transition(...)` 调用。
pub fn collect_transition_calls(body: &[Stmt]) -> Vec<TransitionCall> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| {
        if let Stmt::Expr { expr, line } = stmt {
            collect_transitions_in(expr, &mut out, *line);
        }
    });
    out
}

/// 收集 `transaction { ... } on_abort(..) { ... }` 块。
pub fn collect_transactions(body: &[Stmt]) -> Vec<TransactionBlock> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| {
        if let Stmt::Transaction {
            body,
            on_abort,
            line,
            ..
        } = stmt
        {
            // 只看事务体；`on_abort` 处理器里的 `return` 不算事务内的 return。
            let has_direct_return = body.iter().any(|s| matches!(s, Stmt::Return { .. }));
            out.push(TransactionBlock {
                has_direct_return,
                has_on_abort: on_abort.is_some(),
                line: *line,
            });
        }
    });
    out
}

// ---------- 遍历 ----------

/// 深度遍历语句序列（含嵌套块与表达式内的块）。
fn walk_stmts(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::Let { init, .. } => walk_expr(init, f),
            Stmt::Expr { expr, .. } => walk_expr(expr, f),
            Stmt::Return { value: Some(v), .. } => walk_expr(v, f),
            Stmt::Return { value: None, .. } => {}
            Stmt::Raise { error, .. } => walk_expr(error, f),
            Stmt::Transaction { body, on_abort, .. } => {
                walk_stmts(body, f);
                if let Some(b) = on_abort {
                    walk_stmts(&b.stmts, f);
                }
            }
            Stmt::While { cond, body, .. } => {
                walk_expr(cond, f);
                walk_stmts(body, f);
            }
            Stmt::For { iter, body, .. } => {
                walk_expr(iter, f);
                walk_stmts(body, f);
            }
            Stmt::Assign { value, .. } => walk_expr(value, f),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

fn walk_expr(expr: &Expr, f: &mut dyn FnMut(&Stmt)) {
    match expr {
        Expr::Field { base, .. } => walk_expr(base, f),
        Expr::Call { callee, args } => {
            walk_expr(callee, f);
            for a in args {
                walk_arg(a, f);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            walk_expr(receiver, f);
            for a in args {
                walk_arg(a, f);
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            walk_expr(lhs, f);
            walk_expr(rhs, f);
        }
        Expr::Unary { operand, .. } => walk_expr(operand, f),
        Expr::Match { scrutinee, arms } => {
            walk_expr(scrutinee, f);
            for a in arms {
                match &a.body {
                    MatchBody::Expr(e) => walk_expr(e, f),
                    MatchBody::Stmt(s) => walk_stmts(std::slice::from_ref(s), f),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            walk_expr(cond, f);
            walk_expr(then_branch, f);
            if let Some(e) = else_branch {
                walk_expr(e, f);
            }
        }
        Expr::Block { stmts } => walk_stmts(stmts, f),
        Expr::Or { expr, handler } => {
            walk_expr(expr, f);
            match handler {
                OrHandler::Raise { error } => walk_expr(error, f),
                OrHandler::Block(b) => walk_stmts(&b.stmts, f),
            }
        }
        Expr::Range { start, end } => {
            walk_expr(start, f);
            walk_expr(end, f);
        }
        Expr::IntLiteral(_)
        | Expr::StringLiteral(_)
        | Expr::BoolLiteral(_)
        | Expr::Path { .. }
        | Expr::Ident(_) => {}
    }
}

fn walk_arg(arg: &Arg, f: &mut dyn FnMut(&Stmt)) {
    match arg {
        Arg::Positional(e) => walk_expr(e, f),
        Arg::Named { value, .. } => walk_expr(value, f),
    }
}

// ---------- 抽取 ----------

fn collect_db_calls_in(expr: &Expr, out: &mut Vec<DbWriteCall>, line: usize) {
    match expr {
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            if let Expr::Field { base, name } = &**receiver {
                if let Expr::Ident(root) = &**base {
                    if root == "db" {
                        out.push(DbWriteCall {
                            entity: name.clone(),
                            method: method.clone(),
                            args: args
                                .iter()
                                .filter_map(|a| match a {
                                    Arg::Named { name, value } => {
                                        Some((name.clone(), expr_text(value)))
                                    }
                                    Arg::Positional(_) => None,
                                })
                                .collect(),
                            is_write: is_write_method(method),
                            line,
                        });
                    }
                }
            }
        }
        Expr::Or { expr, .. } => collect_db_calls_in(expr, out, line),
        _ => {}
    }
}

fn collect_outbox_in(expr: &Expr, out: &mut Vec<OutboxEnqueueCall>, line: usize) {
    match expr {
        // `outbox.enqueue(event.X(...))` —— `outbox` 是小写标识符，
        // 因此 `outbox.enqueue(...)` 解析为方法调用。
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            if method == "enqueue" {
                if let Expr::Ident(root) = &**receiver {
                    if root == "outbox" {
                        if let Some(Arg::Positional(first)) = args.first() {
                            if let Some(event) = event_name(first) {
                                out.push(OutboxEnqueueCall {
                                    event_name: event,
                                    line,
                                });
                            }
                        }
                    }
                }
            }
        }
        Expr::Call { callee, args } => {
            if let Expr::Field { base, name } = &**callee {
                if name == "enqueue" {
                    if let Expr::Ident(root) = &**base {
                        if root == "outbox" {
                            if let Some(Arg::Positional(first)) = args.first() {
                                if let Some(event) = event_name(first) {
                                    out.push(OutboxEnqueueCall {
                                        event_name: event,
                                        line,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        Expr::Or { expr, .. } => collect_outbox_in(expr, out, line),
        _ => {}
    }
}

fn collect_transitions_in(expr: &Expr, out: &mut Vec<TransitionCall>, line: usize) {
    match expr {
        Expr::Call { callee, args } => {
            if let Expr::Ident(name) = &**callee {
                if name == "transition" {
                    let mut target_state = String::new();
                    let mut has_guard = false;
                    for (i, a) in args.iter().enumerate() {
                        match a {
                            Arg::Positional(e) => {
                                if i == 1 {
                                    target_state = path_text(e);
                                }
                            }
                            Arg::Named { name, .. } => {
                                if name == "expected_version" || name == "when" {
                                    has_guard = true;
                                }
                            }
                        }
                    }
                    if !target_state.is_empty() {
                        out.push(TransitionCall {
                            target_state,
                            has_concurrency_guard: has_guard,
                            line,
                        });
                    }
                }
            }
        }
        Expr::Or { expr, .. } => collect_transitions_in(expr, out, line),
        _ => {}
    }
}

/// 取出 `event.<Name>` 的名字。
///
/// `event.StockReserved(...)` 中 `event` 是小写标识符，因此整个调用解析为
/// 方法调用（receiver = `event`，method = `StockReserved`）。
fn event_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::MethodCall {
            receiver, method, ..
        } => match &**receiver {
            Expr::Ident(root) if root == "event" => Some(method.clone()),
            _ => None,
        },
        Expr::Call { callee, .. } => match &**callee {
            Expr::Field { base, name } => match &**base {
                Expr::Ident(root) if root == "event" => Some(name.clone()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// 路径表达式的文本（`ReservationStatus.Reserved`）。
fn path_text(expr: &Expr) -> String {
    match expr {
        Expr::Path { segments } => segments.join("."),
        Expr::Field { base, name } => format!("{}.{}", path_text(base), name),
        _ => expr_text(expr),
    }
}

/// 方法名是否属于写操作。
pub fn is_write_method(method: &str) -> bool {
    method.starts_with("set_")
        || method.starts_with("insert")
        || method.starts_with("update")
        || method.starts_with("delete")
        || method.ends_with("_all")
        || method.ends_with("_many")
        || method == "upsert"
        || method == "get_or_init"
        || method == "increment"
        || method == "decrement"
}

/// 把表达式还原为紧凑文本（用于具名实参的值）。
pub fn expr_text(expr: &Expr) -> String {
    match expr {
        Expr::IntLiteral(n) => n.to_string(),
        Expr::StringLiteral(s) => format!("\"{}\"", s),
        Expr::BoolLiteral(b) => b.to_string(),
        Expr::Ident(s) => s.clone(),
        Expr::Path { segments } => segments.join("."),
        Expr::Field { base, name } => format!("{}.{}", expr_text(base), name),
        Expr::Call { callee, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => expr_text(e),
                    Arg::Named { name, value } => format!("{}: {}", name, expr_text(value)),
                })
                .collect();
            format!("{}({})", expr_text(callee), a.join(", "))
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => expr_text(e),
                    Arg::Named { name, value } => format!("{}: {}", name, expr_text(value)),
                })
                .collect();
            format!("{}.{}({})", expr_text(receiver), method, a.join(", "))
        }
        Expr::Binary { op, lhs, rhs } => {
            format!("{} {} {}", expr_text(lhs), binop_text(*op), expr_text(rhs))
        }
        Expr::Unary { op, operand } => format!("{}{}", unop_text(*op), expr_text(operand)),
        Expr::Match { .. } => "match { .. }".to_string(),
        Expr::If { .. } => "if { .. }".to_string(),
        Expr::Block { .. } => "{ .. }".to_string(),
        Expr::Or { expr, .. } => format!("{} or ..", expr_text(expr)),
        Expr::Range { start, end } => {
            format!("{}..{}", expr_text(start), expr_text(end))
        }
    }
}

fn binop_text(op: crate::expr::BinOp) -> &'static str {
    use crate::expr::BinOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Rem => "%",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        And => "&&",
        Or => "||",
    }
}

fn unop_text(op: crate::expr::UnOp) -> &'static str {
    match op {
        crate::expr::UnOp::Neg => "-",
        crate::expr::UnOp::Not => "!",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn body(src: &str) -> Vec<Stmt> {
        let tokens = Lexer::new(src).tokenize();
        Parser::new(tokens.clone()).parse_stmt_list(tokens)
    }

    #[test]
    fn collects_db_write_call_with_named_args() {
        let stmts = body("db.Sku.set_available(id: sku_id, available_qty: next_qty);");
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].entity, "Sku");
        assert_eq!(calls[0].method, "set_available");
        assert!(calls[0]
            .args
            .iter()
            .any(|(n, v)| n == "available_qty" && v == "next_qty"));
        assert!(calls[0].is_write);
    }

    #[test]
    fn collects_db_read_call_as_non_write() {
        let stmts = body("db.Sku.get(sku_id);");
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert!(!calls[0].is_write);
    }

    #[test]
    fn collects_calls_inside_transaction_body() {
        let stmts = body("transaction { db.Sku.set_x(id: id); } on_abort(e) { return Err(e); }");
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "set_x");
    }

    #[test]
    fn collects_outbox_call() {
        let stmts = body("outbox.enqueue(event.StockReserved(order_id));");
        let calls = collect_outbox_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].event_name, "StockReserved");
    }

    #[test]
    fn collects_transition_call_with_guard() {
        let stmts = body(
            "transition(res.status, ReservationStatus.Reserved, expected_version: res.version);",
        );
        let calls = collect_transition_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].target_state, "ReservationStatus.Reserved");
        assert!(calls[0].has_concurrency_guard);
    }

    #[test]
    fn collects_transaction_block_flags() {
        let stmts = body(
            "transaction { db.Sku.set_x(id: id); return Err(E); } on_abort(e) { return Err(e); }",
        );
        let txs = collect_transactions(&stmts);
        assert_eq!(txs.len(), 1);
        assert!(txs[0].has_direct_return);
        assert!(txs[0].has_on_abort);
    }

    #[test]
    fn transaction_without_on_abort_is_flagged() {
        let stmts = body("transaction { db.Sku.set_x(id: id); }");
        let txs = collect_transactions(&stmts);
        assert_eq!(txs.len(), 1);
        assert!(!txs[0].has_on_abort);
        assert!(!txs[0].has_direct_return);
    }

    #[test]
    fn on_abort_return_does_not_count_as_transaction_return() {
        let stmts = body("transaction { db.Sku.set_x(id: id); } on_abort(e) { return Err(e); }");
        let txs = collect_transactions(&stmts);
        assert!(!txs[0].has_direct_return);
    }

    #[test]
    fn or_raise_error_is_not_a_call_argument() {
        // `or raise E` 的 E 不是 db 调用的实参。
        let stmts = body("db.Sku.set_x(id: id) or raise ReserveError.Conflict;");
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].args.len(), 1);
        assert_eq!(calls[0].args[0].0, "id");
    }
}
