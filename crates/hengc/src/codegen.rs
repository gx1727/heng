//! Rust 代码生成。
//!
//! M2-2a-1 只生成**类型层**：`type` / `state` / `schema` / `enum`。
//! rule 函数体在 M2-2a-2 生成。

use std::fmt::Write;

use crate::expr::{Arg, BinOp, Expr, MatchBody, OrHandler, Pattern, Stmt, UnOp};
use crate::hir::{HirProgram, HirRule, HirTypeKind};

/// schema 实体对应的 Rust 结构体名（加 `Row` 后缀避免与 ID 类型重名）。
pub fn schema_struct_name(entity: &str) -> String {
    format!("{}Row", entity)
}

/// 把 Heng 类型名映射为 Rust 类型名。未知类型回退为 `i64`（不 panic）。
pub fn rust_type_name(hir: &HirProgram, name: &str) -> String {
    let base = match name.find('<') {
        Some(i) => &name[..i],
        None => name,
    };
    match base {
        "Int" => "i64".to_string(),
        "UInt" => "u64".to_string(),
        "Bool" => "bool".to_string(),
        "String" => "String".to_string(),
        "Bytes" => "Vec<u8>".to_string(),
        "Timestamp" => "i64".to_string(),
        "Duration" => "i64".to_string(),
        "Option" | "Result" | "List" | "Map" => {
            // 泛型实参也要映射（`Result<Int, String>` → `Result<i64, String>`）。
            match (name.find('<'), name.rfind('>')) {
                (Some(open), Some(close)) if close > open => {
                    let args: Vec<String> = name[open + 1..close]
                        .split(',')
                        .map(|a| rust_type_name(hir, a.trim()))
                        .collect();
                    format!("{}<{}>", base, args.join(", "))
                }
                _ => name.to_string(),
            }
        }
        _ => {
            // schema 实体 → 生成的 `XxxRow` 结构体。
            if hir.schemas.iter().any(|s| s.entity == base) {
                return schema_struct_name(base);
            }
            // 声明的类型、状态、枚举都是合法的类型名。
            if hir.types.iter().any(|t| t.name == base)
                || hir.states.iter().any(|s| s.name == base)
                || hir.enums.iter().any(|e| e.name == base)
            {
                base.to_string()
            } else {
                // 未知类型回退：不 panic，也不生成非法 Rust。
                "i64".to_string()
            }
        }
    }
}

/// 生成类型层的 Rust 源码。
pub fn generate_types(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("// 由 hengc 自动生成，请勿手工修改。\n\n");

    for t in &hir.types {
        match &t.kind {
            HirTypeKind::Int { min, max } => {
                let _ = writeln!(out, "pub type {} = i64;", t.name);
                if let Some(m) = min {
                    let _ = writeln!(out, "pub const {}_MIN: i64 = {};", t.name.to_uppercase(), m);
                }
                if let Some(m) = max {
                    let _ = writeln!(out, "pub const {}_MAX: i64 = {};", t.name.to_uppercase(), m);
                }
                out.push('\n');
            }
            HirTypeKind::Decimal {
                currency,
                scale,
                min,
                max,
            } => {
                let _ = writeln!(out, "pub type {} = i64;", t.name);
                let _ = writeln!(
                    out,
                    "pub const {}_CURRENCY: &str = \"{}\";",
                    t.name.to_uppercase(),
                    currency
                );
                let _ = writeln!(
                    out,
                    "pub const {}_SCALE: u32 = {};",
                    t.name.to_uppercase(),
                    scale
                );
                if let Some(m) = min {
                    let _ = writeln!(out, "pub const {}_MIN: i64 = {};", t.name.to_uppercase(), m);
                }
                if let Some(m) = max {
                    let _ = writeln!(out, "pub const {}_MAX: i64 = {};", t.name.to_uppercase(), m);
                }
                out.push('\n');
            }
            HirTypeKind::Id { entity } => {
                let _ = writeln!(out, "#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]");
                let _ = writeln!(out, "pub struct {}(pub u64);", t.name);
                let _ = writeln!(out, "impl {} {{", t.name);
                let _ = writeln!(out, "    pub fn new(v: u64) -> Self {{ Self(v) }}");
                let _ = writeln!(out, "    pub fn get(&self) -> u64 {{ self.0 }}");
                let _ = writeln!(out, "}}");
                let _ = writeln!(out, "// 关联实体: {}", entity);
                out.push('\n');
            }
            HirTypeKind::Alias { target } => {
                let _ = writeln!(
                    out,
                    "pub type {} = {};",
                    t.name,
                    rust_type_name(hir, target)
                );
                out.push('\n');
            }
            // 类型参数是泛型函数的占位名，不产出任何 Rust 项。
            HirTypeKind::TypeParam { .. } => {}
        }
    }

    for s in &hir.states {
        let _ = writeln!(out, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]");
        let _ = writeln!(out, "pub enum {} {{", s.name);
        for v in &s.variants {
            let _ = writeln!(out, "    {},", v);
        }
        out.push_str("}\n\n");
    }

    for e in &hir.enums {
        let _ = writeln!(out, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]");
        let _ = writeln!(out, "pub enum {} {{", e.name);
        for v in &e.variants {
            let _ = writeln!(out, "    {},", v);
        }
        out.push_str("}\n\n");
    }

    for s in &hir.schemas {
        let _ = writeln!(out, "#[derive(Debug, Clone, PartialEq)]");
        let _ = writeln!(out, "pub struct {} {{", schema_struct_name(&s.entity));
        for f in &s.fields {
            let _ = writeln!(out, "    pub {}: {},", f.name, rust_type_name(hir, &f.ty));
        }
        out.push_str("}\n\n");
    }

    out
}

/// 生成上下文。
#[derive(Clone)]
pub struct CodegenCtx<'a> {
    pub hir: &'a HirProgram,
    pub rule_name: String,
    /// rule 参数的类型（用于判断 ID 类型需要 `.get()`）。
    pub param_types: std::collections::HashMap<String, String>,
    /// rule 的错误类型（`Result<T, E>` 的 `E`）；没有则为空串。
    pub error_type: String,
    /// context 绑定名（这些是 `Option<T>`，字段访问需要先解包）。
    pub option_bindings: std::collections::HashSet<String>,
    /// 已声明的 function 名（调用它们时生成 `snake(name)` 而不是原名）。
    pub function_names: std::collections::HashSet<String>,
    /// 统一结果出口的标签：`Some` 时顶层 `return` / `raise` / `or raise` 改写为 `break '<label>`。
    pub exit_label: Option<String>,
    /// 正在生成事务闭包体：闭包内的 `return` / `raise` 只退出闭包，不能跳出结果块。
    pub in_transaction: bool,
}

/// 当前语句是否可以跳出统一结果出口（事务闭包内不行）。
fn exit_label_of<'a>(ctx: &'a CodegenCtx) -> Option<&'a str> {
    if ctx.in_transaction {
        None
    } else {
        ctx.exit_label.as_deref()
    }
}

/// 从 rule 的返回类型中取出 Ok 类型（`Result<T, E>` → `T`）。
pub fn ok_type_of(hir: &HirProgram, r: &HirRule) -> Option<String> {
    let rt = r.return_type.as_ref()?;
    if !rt.starts_with("Result<") {
        return None;
    }
    let inner = &rt["Result<".len()..rt.len().saturating_sub(1)];
    let (ok, _err) = inner.split_once(',')?;
    Some(rust_type_name(hir, ok.trim()))
}

/// 从 rule 的返回类型中取出错误类型（`Result<T, E>` → `E`）。
pub fn error_type_of(hir: &HirProgram, r: &HirRule) -> String {
    match &r.return_type {
        Some(rt) if rt.starts_with("Result<") => {
            let inner = &rt["Result<".len()..rt.len().saturating_sub(1)];
            match inner.rsplit_once(',') {
                Some((_, e)) => rust_type_name(hir, e.trim()),
                None => String::new(),
            }
        }
        _ => String::new(),
    }
}

/// 路径 → Rust 路径（`A.B` → `A::B`）。
pub fn rust_path(segments: &[String]) -> String {
    segments.join("::")
}

/// 二元运算符文本。
pub fn binop_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

/// 一元运算符文本。
pub fn unop_text(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Not => "!",
    }
}

/// 表达式是否是 `db.<Entity>.<op>(...)` 形态。
pub fn is_db_call(expr: &Expr) -> bool {
    match expr {
        Expr::MethodCall { receiver, .. } => match &**receiver {
            Expr::Field { base, .. } => {
                matches!(&**base, Expr::Ident(r) if r == "db")
            }
            Expr::Ident(r) => r == "outbox",
            _ => false,
        },
        _ => false,
    }
}

/// 生成 db / outbox / transition 调用的 Rust 代码。
///
/// 返回 `None` 表示不是特殊调用，按普通方法调用处理。
fn gen_special_call(
    ctx: &CodegenCtx,
    receiver: &Expr,
    method: &str,
    args: &[Arg],
) -> Option<String> {
    // `db.<Entity>.<op>(...)`
    if let Expr::Field { base, name } = receiver {
        if let Expr::Ident(root) = &**base {
            if root == "db" {
                let entity = name.clone();
                return Some(gen_db_call(ctx, &entity, method, args));
            }
        }
    }
    // `outbox.enqueue(event.<Name>(...))`
    if let Expr::Ident(root) = receiver {
        if root == "outbox" && method == "enqueue" {
            return Some(gen_outbox_call(ctx, args));
        }
    }
    // `transition(cur, Target, expected_version: v)`
    if let Expr::Ident(f) = receiver {
        if f == "transition" {
            let cur = match args.first() {
                Some(Arg::Positional(e)) => gen_expr(ctx, e),
                _ => "todo!()".to_string(),
            };
            let target = match args.get(1) {
                Some(Arg::Positional(e)) => gen_expr(ctx, e),
                _ => "todo!()".to_string(),
            };
            let ver = match args.iter().find_map(|a| match a {
                Arg::Named { name, value } if name == "expected_version" => {
                    Some(format!("Some({})", gen_expr(ctx, value)))
                }
                _ => None,
            }) {
                Some(v) => v,
                None => "None".to_string(),
            };
            // 目标状态类型决定用哪个守卫方法（ctx.transition_<state>）。
            let state = target.split("::").next().unwrap_or("State").to_string();
            let method = format!("transition_{}", snake(&state));
            return Some(format!("ctx.{}({}, {}, {})?", method, cur, target, ver));
        }
    }
    None
}

/// 生成 `db.<Entity>.<op>(...)`。
fn gen_db_call(ctx: &CodegenCtx, entity: &str, method: &str, args: &[Arg]) -> String {
    let table = snake(entity);
    let schema = ctx.hir.schemas.iter().find(|s| s.entity == entity).cloned();

    // 位置参数与具名参数
    let mut named: Vec<(String, String)> = Vec::new();
    let mut positional: Vec<String> = Vec::new();
    for a in args {
        match a {
            Arg::Positional(e) => positional.push(gen_expr(ctx, e)),
            Arg::Named { name, value } => named.push((name.clone(), gen_expr(ctx, value))),
        }
    }
    let named_get =
        |n: &str| -> Option<String> { named.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()) };

    // 主键实参：`id` 具名参数，或第一个位置参数。
    let key_expr = named_get("id").or_else(|| positional.first().cloned());
    let key_i64 = match &key_expr {
        Some(k) => key_as_i64(ctx, k),
        None => "0".to_string(),
    };

    if method == "get" {
        // `db.X.get(k)` → `Ok(ctx.x().get(k))`
        let arg = key_expr.unwrap_or_else(|| "0".to_string());
        return format!(
            "Ok::<_, crate::runtime::DbError>(ctx.{}().get({}))",
            table,
            key_as_i64(ctx, &arg)
        );
    }

    if method == "insert" {
        // `db.X.insert(f: v, ...)` → `ctx.x().insert(XRow { ... })`
        let row = schema_struct_name(entity);
        let fields = match &schema {
            Some(s) => s
                .fields
                .iter()
                .map(|f| {
                    let v = named_get(&f.name)
                        .or_else(|| positional.first().cloned())
                        .unwrap_or_else(|| zero_value(ctx.hir, &f.ty));
                    format!("{}: {}", f.name, v)
                })
                .collect::<Vec<_>>()
                .join(", "),
            None => String::new(),
        };
        return format!("ctx.{}().insert({} {{ {} }})", table, row, fields);
    }

    // 其余写操作：更新字段
    let ver = named_get("expected_version")
        .map(|v| format!("Some({})", v))
        .unwrap_or_else(|| "None".to_string());
    let mut assigns: Vec<String> = Vec::new();
    if let Some(s) = &schema {
        for f in &s.fields {
            if f.name == "id" || f.name == "version" {
                continue;
            }
            if let Some(v) = named_get(&f.name) {
                assigns.push(format!("row.{} = {};", f.name, v));
            }
        }
    }
    let mut body = String::new();
    for a in &assigns {
        body.push_str(a);
        body.push(' ');
    }
    // 版本自增（乐观锁）
    if let Some(s) = &schema {
        if s.fields.iter().any(|f| f.name == "version") {
            body.push_str("row.version = row.version + 1; ");
        }
    }
    format!(
        "ctx.{}().update({}, {}, |row| {{ {} }})",
        table, key_i64, ver, body
    )
}

/// 生成 `outbox.enqueue(event.<Name>(...))`。
fn gen_outbox_call(ctx: &CodegenCtx, args: &[Arg]) -> String {
    let mut name = String::new();
    let mut payload: Vec<String> = Vec::new();
    if let Some(Arg::Positional(first)) = args.first() {
        // `event.X(...)` 解析为方法调用（receiver = `event`）。
        let (event_name, inner): (Option<String>, &[Arg]) = match first {
            Expr::MethodCall {
                receiver,
                method,
                args,
            } => match &**receiver {
                Expr::Ident(root) if root == "event" => (Some(method.clone()), args),
                _ => (None, &[]),
            },
            Expr::Call { callee, args } => match &**callee {
                Expr::Field { base, name: n } => match &**base {
                    Expr::Ident(root) if root == "event" => (Some(n.clone()), args),
                    _ => (None, &[]),
                },
                _ => (None, &[]),
            },
            _ => (None, &[]),
        };
        if let Some(n) = event_name {
            name = n;
            for a in inner {
                let v = match a {
                    Arg::Positional(e) => gen_expr(ctx, e),
                    Arg::Named { value, .. } => gen_expr(ctx, value),
                };
                payload.push(format!("format!(\"{{:?}}\", {})", v));
            }
        }
    }
    format!(
        "Ok::<_, crate::runtime::DbError>(ctx.outbox().push(crate::runtime::OutboxEvent {{ name: \"{}\".into(), payload: vec![{}] }}))",
        name,
        payload.join(", ")
    )
}

/// 主键表达式转成 i64。
fn key_as_i64(ctx: &CodegenCtx, expr: &str) -> String {
    // 形如 `sku_id` 的标识符：若是 ID 类型则取 `.get()`。
    let base = expr.trim();
    if let Some(ty) = ctx.param_types.get(base) {
        let bare = match ty.find('<') {
            Some(i) => &ty[..i],
            None => ty.as_str(),
        };
        if ctx
            .hir
            .types
            .iter()
            .any(|t| t.name == bare && matches!(t.kind, HirTypeKind::Id { .. }))
        {
            return format!("{}.get() as i64", base);
        }
        return format!("{} as i64", base);
    }
    format!("{} as i64", base)
}

/// 某个类型的零值（用于 insert 时补齐未提供的字段）。
pub fn zero_value(hir: &HirProgram, ty: &str) -> String {
    let base = match ty.find('<') {
        Some(i) => &ty[..i],
        None => ty,
    };
    match base {
        "Int" | "UInt" | "Decimal" | "Timestamp" | "Duration" => "0".to_string(),
        "Bool" => "false".to_string(),
        "String" => "\"\".to_string()".to_string(),
        "Bytes" => "Vec::new()".to_string(),
        _ => {
            if let Some(t) = hir.types.iter().find(|t| t.name == base) {
                if matches!(t.kind, HirTypeKind::Id { .. }) {
                    return format!("{}::new(0)", base);
                }
                return "0".to_string();
            }
            if let Some(s) = hir.states.iter().find(|s| s.name == base) {
                return match s.variants.first() {
                    Some(v) => format!("{}::{}", base, v),
                    None => "0".to_string(),
                };
            }
            if let Some(e) = hir.enums.iter().find(|e| e.name == base) {
                return match e.variants.first() {
                    Some(v) => format!("{}::{}", base, v),
                    None => "0".to_string(),
                };
            }
            "0".to_string()
        }
    }
}

/// context 绑定的快照名。
fn snapshot_names(r: &HirRule) -> Vec<String> {
    r.context.iter().map(|c| c.name.clone()).collect()
}

/// 断言失败时的上下文串：规则名 + 阶段 + 快照。
fn ctx_context(r: &HirRule, phase: &str, params: &[String], snapshots: &[String]) -> String {
    let head = format!("rule={} phase={}", r.name, phase).replace('"', "'");
    // 参数值（requires 阶段还没有快照，但参数本身就是契约的前提）。
    if !params.is_empty() {
        let items: Vec<String> = params.iter().map(|p| format!("&{}", p)).collect();
        return format!(
            "format!(\"{} params={{:?}}\", ({}))",
            head,
            items.join(", ")
        );
    }
    if snapshots.is_empty() {
        return format!("format!(\"{}\")", head);
    }
    // 用引用，避免 Debug 格式化把快照 move 掉。
    let items: Vec<String> = snapshots.iter().map(|s| format!("&__snap_{}", s)).collect();
    format!(
        "format!(\"{} before={{:?}}\", ({}))",
        head,
        items.join(", ")
    )
}

/// rule 的参数名列表。
fn param_names(r: &HirRule) -> Vec<String> {
    r.params.iter().map(|p| p.name.clone()).collect()
}

/// 收集 rule 涉及的状态机合法跃迁（状态名 → 跃迁列表）。
fn state_guards(hir: &HirProgram, _r: &HirRule) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for st in &hir.states {
        if st.transitions.is_empty() {
            continue;
        }
        out.push((st.name.clone(), st.transitions.clone()));
    }
    out
}

/// 生成 Rust 表达式文本。
pub fn gen_expr(ctx: &CodegenCtx, expr: &Expr) -> String {
    match expr {
        Expr::IntLiteral(n) => n.to_string(),
        Expr::StringLiteral(s) => format!("{:?}", s),
        Expr::BoolLiteral(b) => b.to_string(),
        Expr::Ident(s) => s.clone(),
        Expr::Path { segments } => rust_path(segments),
        Expr::Field { base, name } => {
            // context 绑定是 `Option<T>`，字段访问需要先解包。
            let base_text = match &**base {
                Expr::Ident(id) if ctx.option_bindings.contains(id) => {
                    format!("{}.as_ref().unwrap()", id)
                }
                _ => gen_expr(ctx, base),
            };
            format!("{}.{}", base_text, name)
        }
        Expr::Call { callee, args } => {
            // `transition(cur, Target, expected_version: v)` 有专门的生成规则。
            if let Expr::Ident(f) = &**callee {
                if f == "transition" {
                    let cur = match args.first() {
                        Some(Arg::Positional(e)) => gen_expr(ctx, e),
                        _ => "todo!()".to_string(),
                    };
                    let target = match args.get(1) {
                        Some(Arg::Positional(e)) => gen_expr(ctx, e),
                        _ => "todo!()".to_string(),
                    };
                    let ver = match args.iter().find_map(|a| match a {
                        Arg::Named { name, value } if name == "expected_version" => {
                            Some(format!("Some({})", gen_expr(ctx, value)))
                        }
                        _ => None,
                    }) {
                        Some(v) => v,
                        None => "None".to_string(),
                    };
                    let state = target.split("::").next().unwrap_or("State").to_string();
                    let method = format!("transition_{}", snake(&state));
                    return format!(
                        "ctx.{}({}, {}, {}).unwrap_or_else(|e| panic!(\"{{}}\", e))",
                        method, cur, target, ver
                    );
                }
            }
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => gen_expr(ctx, e),
                    Arg::Named { name, value } => {
                        format!("{}: {}", name, gen_expr(ctx, value))
                    }
                })
                .collect();
            // 调用 function：`ApplyDiscount(...)` → `apply_discount(...)`。
            let callee_text = match callee_name(callee) {
                Some(name) if ctx.function_names.contains(&name) => snake(&name),
                _ => gen_expr(ctx, callee),
            };
            format!("{}({})", callee_text, a.join(", "))
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            // db / outbox 调用有专门生成规则。
            if let Some(code) = gen_special_call(ctx, receiver, method, args) {
                return code;
            }
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => gen_expr(ctx, e),
                    Arg::Named { name, value } => {
                        format!("{}: {}", name, gen_expr(ctx, value))
                    }
                })
                .collect();
            format!("{}.{}({})", gen_expr(ctx, receiver), method, a.join(", "))
        }
        Expr::Binary { op, lhs, rhs } => format!(
            "{} {} {}",
            gen_expr(ctx, lhs),
            binop_text(*op),
            gen_expr(ctx, rhs)
        ),
        Expr::Unary { op, operand } => {
            format!("{}{}", unop_text(*op), gen_expr(ctx, operand))
        }
        Expr::Match { scrutinee, arms } => {
            let mut out = format!("match {} {{", gen_expr(ctx, scrutinee));
            for arm in arms {
                let (body, sep) = match &arm.body {
                    MatchBody::Expr(e) => (gen_expr(ctx, e), ","),
                    // 语句体必须用花括号包起来，且不能再加逗号。
                    MatchBody::Stmt(s) => (format!("{{ {} }}", gen_stmt(ctx, s, 2).trim_end()), ""),
                };
                out.push_str(&format!(
                    "\n        {} => {}{}",
                    gen_pattern(&arm.pattern),
                    body,
                    sep
                ));
            }
            out.push_str("\n    }");
            out
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut out = format!("if {} {{", gen_expr(ctx, cond));
            out.push_str(&gen_block(ctx, block_stmts(then_branch), 2));
            out.push_str("\n    }");
            if let Some(e) = else_branch {
                out.push_str(&format!(
                    " else {{ {} }}",
                    gen_block(ctx, block_stmts(e), 2)
                ));
            }
            out
        }
        Expr::Block { stmts } => format!("{{ {} }}", gen_block(ctx, stmts, 2)),
        Expr::Or { expr, handler } => gen_or(ctx, expr, handler),
        Expr::Range { start, end } => {
            format!("{}..{}", gen_expr(ctx, start), gen_expr(ctx, end))
        }
    }
}

/// 生成 `or` 处理。
///
/// v0.1 的近似规则：db 调用返回 `Result`，其余表达式按 `Option` 处理。
/// 完整判定需要类型检查（v0.2）。
fn gen_or(ctx: &CodegenCtx, expr: &Expr, handler: &OrHandler) -> String {
    let inner = gen_expr(ctx, expr);
    let is_result = is_db_call(expr);
    match handler {
        OrHandler::Raise { error } => {
            let e = gen_expr(ctx, error);
            // 统一结果出口内用 `match` + `break`，避免 `?` 直接返回而跳过 ensures。
            if let Some(label) = exit_label_of(ctx) {
                if is_result {
                    format!(
                        "match {} {{ Ok(v) => v, Err(_) => break {} Err({}) }}",
                        inner, label, e
                    )
                } else {
                    format!(
                        "match {} {{ Some(v) => v, None => break {} Err({}) }}",
                        inner, label, e
                    )
                }
            } else if is_result {
                format!("{}.map_err(|_| {})?", inner, e)
            } else {
                format!("{}.ok_or({})?", inner, e)
            }
        }
        OrHandler::Block(b) => {
            let body = gen_block(ctx, &b.stmts, 2);
            if is_result {
                format!("match {} {{ Ok(v) => v, Err(_) => {{ {} }} }}", inner, body)
            } else {
                format!("match {} {{ Some(v) => v, None => {{ {} }} }}", inner, body)
            }
        }
    }
}

/// 生成模式文本。
pub fn gen_pattern(p: &Pattern) -> String {
    match p {
        Pattern::Wildcard => "_".to_string(),
        Pattern::Binding(name) => name.clone(),
        Pattern::IntLiteral(n) => n.to_string(),
        Pattern::Variant { path, binding } => match binding {
            Some(b) => format!("{}({})", rust_path(path), b),
            None => rust_path(path),
        },
    }
}

/// 取出 `Expr::Block` 的语句序列。
fn block_stmts(e: &Expr) -> &[Stmt] {
    match e {
        Expr::Block { stmts } => stmts,
        _ => &[],
    }
}

/// 生成 Rust 语句文本（以换行结尾）。
pub fn gen_stmt(ctx: &CodegenCtx, stmt: &Stmt, indent: usize) -> String {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Let { name, ty, init, .. } => match ty {
            Some(t) => format!(
                "{}let mut {}: {} = {};\n",
                pad,
                name,
                rust_type_name(ctx.hir, t),
                gen_expr(ctx, init)
            ),
            None => format!("{}let mut {} = {};\n", pad, name, gen_expr(ctx, init)),
        },
        Stmt::Expr { expr, .. } => {
            // db 调用的 Result 若被直接丢弃，错误会被静默吞掉——显式提示。
            if is_db_call(expr) {
                format!(
                    "{}// 警告: db 调用的错误未被处理（建议用 `or raise`）\n{}let _ = {};\n",
                    pad,
                    pad,
                    gen_expr(ctx, expr)
                )
            } else {
                format!("{}{};\n", pad, gen_expr(ctx, expr))
            }
        }
        Stmt::Return { value, .. } => match (exit_label_of(ctx), value) {
            (Some(label), Some(v)) => format!("{}break {} {};\n", pad, label, gen_expr(ctx, v)),
            (Some(label), None) => format!("{}break {};\n", pad, label),
            (None, Some(v)) => format!("{}return {};\n", pad, gen_expr(ctx, v)),
            (None, None) => format!("{}return;\n", pad),
        },
        Stmt::Raise { error, .. } => {
            let e = gen_expr(ctx, error);
            match exit_label_of(ctx) {
                Some(label) => format!("{}break {} Err({});\n", pad, label, e),
                None => format!("{}return Err({});\n", pad, e),
            }
        }
        Stmt::Transaction {
            body,
            on_abort,
            on_abort_param,
            ..
        } => gen_transaction(
            ctx,
            body,
            on_abort.as_ref(),
            on_abort_param.as_deref(),
            indent,
        ),
        Stmt::While { cond, body, .. } => {
            let mut out = format!("{}while {} {{\n", pad, gen_expr(ctx, cond));
            out.push_str(&gen_block(ctx, body, indent + 1));
            out.push_str(&format!("{}}}\n", pad));
            out
        }
        Stmt::For {
            var, iter, body, ..
        } => {
            let mut out = format!("{}for {} in {} {{\n", pad, var, gen_expr(ctx, iter));
            out.push_str(&gen_block(ctx, body, indent + 1));
            out.push_str(&format!("{}}}\n", pad));
            out
        }
        Stmt::Break { .. } => format!("{}break;\n", pad),
        Stmt::Continue { .. } => format!("{}continue;\n", pad),
        Stmt::Assign { name, value, .. } => {
            format!("{}{} = {};\n", pad, name, gen_expr(ctx, value))
        }
    }
}

/// 生成语句块。
pub fn gen_block(ctx: &CodegenCtx, stmts: &[Stmt], indent: usize) -> String {
    let mut out = String::new();
    for s in stmts {
        out.push_str(&gen_stmt(ctx, s, indent));
    }
    out
}

/// 生成事务块。
///
/// v0.1：事务体失败时回滚所有表，然后执行 `on_abort` 体。
fn gen_transaction(
    ctx: &CodegenCtx,
    body: &[Stmt],
    on_abort: Option<&crate::expr::Block>,
    on_abort_param: Option<&str>,
    indent: usize,
) -> String {
    let pad = "    ".repeat(indent);
    let mut out = String::new();
    let err_ty = if ctx.error_type.is_empty() {
        "()".to_string()
    } else {
        ctx.error_type.clone()
    };
    out.push_str(&format!("{}if let Err(e) = ctx.begin() {{\n", pad));
    out.push_str(&format!(
        "{}    crate::runtime::transaction_backend_failed(\"{}\", \"begin\", e);\n",
        pad, ctx.rule_name
    ));
    out.push_str(&format!("{}}}\n", pad));
    out.push_str(&format!(
        "{}let tx_result: Result<(), {}> = (|| {{\n",
        pad, err_ty
    ));
    // 事务闭包内的 `return` / `raise` 只结束闭包，交由 rollback 处理。
    let mut tx_ctx = ctx.clone();
    tx_ctx.in_transaction = true;
    out.push_str(&gen_block(&tx_ctx, body, indent + 2));
    out.push_str(&format!("{}    Ok(())\n", pad));
    out.push_str("})();\n");
    out.push_str(&format!("{}match tx_result {{\n", pad));
    out.push_str(&format!("{}    Ok(()) => {{\n", pad));
    out.push_str(&format!("{}        if let Err(e) = ctx.commit() {{\n", pad));
    out.push_str(&format!(
        "{}            crate::runtime::transaction_backend_failed(\"{}\", \"commit\", e);\n",
        pad, ctx.rule_name
    ));
    out.push_str(&format!("{}        }}\n", pad));
    out.push_str(&format!("{}    }}\n", pad));
    out.push_str(&format!("{}    Err(e) => {{\n", pad));
    out.push_str(&format!(
        "{}        if let Err(rollback_error) = ctx.rollback() {{\n",
        pad
    ));
    out.push_str(&format!(
        "{}            crate::runtime::transaction_rollback_failed(\"{}\", &e, rollback_error);\n",
        pad, ctx.rule_name
    ));
    out.push_str(&format!("{}        }}\n", pad));
    let mut abort_returns = false;
    if let Some(b) = on_abort {
        // 绑定 `on_abort(err)` 的参数名。
        if let Some(p) = on_abort_param {
            out.push_str(&format!("{}        let {} = e;\n", pad, p));
        }
        out.push_str(&gen_block(ctx, &b.stmts, indent + 2));
        abort_returns = matches!(
            b.stmts.last(),
            Some(Stmt::Return { .. } | Stmt::Raise { .. })
        );
    }
    // on_abort 已经返回时不再追加（避免生成不可达语句）。
    if !abort_returns {
        match exit_label_of(ctx) {
            Some(label) => {
                out.push_str(&format!("{}        break {} Err(e.into());\n", pad, label))
            }
            None => out.push_str(&format!("{}        return Err(e.into());\n", pad)),
        }
    }
    out.push_str(&format!("{}    }}\n", pad));
    out.push_str(&format!("{}}}\n", pad));
    out
}

/// 值的种类：数值 / 文本 / 布尔。
fn value_kind(hir: &HirProgram, ty: &str) -> &'static str {
    let base = match ty.find('<') {
        Some(i) => &ty[..i],
        None => ty,
    };
    match base {
        "String" | "Bytes" => "text",
        "Bool" => "bool",
        _ => {
            if hir.states.iter().any(|s| s.name == base) || hir.enums.iter().any(|e| e.name == base)
            {
                // 枚举/状态用变体下标存储，可无损还原。
                "variant"
            } else {
                "int"
            }
        }
    }
}

/// 生成「实体字段 → Value」的表达式。
fn to_value_expr(hir: &HirProgram, ty: &str, expr: &str) -> String {
    match value_kind(hir, ty) {
        "text" => format!("crate::runtime::Value::Text({}.to_string())", expr),
        "bool" => format!("crate::runtime::Value::Bool({})", expr),
        "variant" => {
            let base = ty.split('<').next().unwrap_or(ty);
            let variants: Vec<String> = hir
                .states
                .iter()
                .find(|s| s.name == base)
                .map(|s| s.variants.clone())
                .or_else(|| {
                    hir.enums
                        .iter()
                        .find(|e| e.name == base)
                        .map(|e| e.variants.clone())
                })
                .unwrap_or_default();
            let arms: Vec<String> = variants
                .iter()
                .enumerate()
                .map(|(i, v)| format!("{}::{} => {}", base, v, i))
                .collect();
            if arms.is_empty() {
                return "crate::runtime::Value::Int(0)".to_string();
            }
            format!(
                "crate::runtime::Value::Int(match {} {{ {} }})",
                expr,
                arms.join(", ")
            )
        }
        _ => {
            let base = ty.split('<').next().unwrap_or(ty);
            if let Some(t) = hir.types.iter().find(|t| t.name == base) {
                if matches!(t.kind, HirTypeKind::Id { .. }) {
                    return format!("crate::runtime::Value::Int(({}).get() as i64)", expr);
                }
            }
            format!("crate::runtime::Value::Int({} as i64)", expr)
        }
    }
}

/// 生成「Value → 实体字段」的表达式。
fn from_value_expr(hir: &HirProgram, ty: &str, expr: &str) -> String {
    let base = ty.split('<').next().unwrap_or(ty);
    match value_kind(hir, ty) {
        "text" => format!("{}.as_text()", expr),
        "bool" => format!("({} != 0)", expr),
        "variant" => {
            let variants: Vec<String> = hir
                .states
                .iter()
                .find(|s| s.name == base)
                .map(|s| s.variants.clone())
                .or_else(|| {
                    hir.enums
                        .iter()
                        .find(|e| e.name == base)
                        .map(|e| e.variants.clone())
                })
                .unwrap_or_default();
            let arms: Vec<String> = variants
                .iter()
                .enumerate()
                .map(|(i, v)| format!("{} => {}::{}", i, base, v))
                .collect();
            let fallback = variants
                .first()
                .map(|v| format!("{}::{}", base, v))
                .unwrap_or_else(|| "0".to_string());
            format!(
                "match {} {{ {}, _ => {} }}",
                expr,
                arms.join(", "),
                fallback
            )
        }
        _ => {
            if let Some(t) = hir.types.iter().find(|t| t.name == base) {
                if matches!(t.kind, HirTypeKind::Id { .. }) {
                    return format!("{}::new({} as u64)", base, expr);
                }
            }
            format!("{} as i64", expr)
        }
    }
}

/// 生成每个实体的行↔列转换器。
pub fn generate_converters(hir: &HirProgram) -> String {
    let mut out = String::new();
    for s in &hir.schemas {
        let row = schema_struct_name(&s.entity);
        let _ = writeln!(out, "impl {} {{", row);
        let _ = writeln!(
            out,
            "    pub fn to_values(&self) -> Vec<crate::runtime::Value> {{"
        );
        out.push_str("        vec![\n");
        for f in &s.fields {
            let _ = writeln!(
                out,
                "            {},",
                to_value_expr(hir, &f.ty, &format!("self.{}", f.name))
            );
        }
        out.push_str("        ]\n    }\n");
        let _ = writeln!(
            out,
            "    pub fn from_values(v: &[crate::runtime::Value]) -> Self {{"
        );
        out.push_str("        Self {\n");
        for (i, f) in s.fields.iter().enumerate() {
            let _ = writeln!(
                out,
                "            {}: {},",
                f.name,
                from_value_expr(hir, &f.ty, &format!("v[{}].as_int()", i))
            );
        }
        out.push_str("        }\n    }\n}\n\n");
    }
    out
}

/// 生成 schema 描述（表名、列名、版本列下标）。
pub fn generate_schema_desc(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str(
        "pub fn schema() -> crate::runtime::Schema {\n    crate::runtime::Schema { tables: vec![\n",
    );
    for s in &hir.schemas {
        let cols: Vec<String> = s
            .fields
            .iter()
            .map(|f| {
                let ty = match value_kind(hir, &f.ty) {
                    "text" => "crate::runtime::ColumnTy::Text",
                    "bool" => "crate::runtime::ColumnTy::Bool",
                    _ => "crate::runtime::ColumnTy::BigInt",
                };
                format!(
                    "crate::runtime::ColumnSchema {{ name: \"{}\".into(), ty: {} }}",
                    f.name, ty
                )
            })
            .collect();
        let version_col = match s.fields.iter().position(|f| f.name == "version") {
            Some(i) => format!("Some({})", i),
            None => "None".to_string(),
        };
        let _ = writeln!(
            out,
            "            crate::runtime::TableSchema {{ name: \"{}\".into(), columns: vec![{}], version_col: {} }},",
            s.entity,
            cols.join(", "),
            version_col
        );
    }
    out.push_str("        ] }\n}\n");
    out
}

/// 实体名 → 蛇形命名（`StockReservation` → `stock_reservation`）。
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// 首字母大写（用于类型名）。
pub fn capitalize(name: &str) -> String {
    let mut cs = name.chars();
    match cs.next() {
        Some(c) => c.to_uppercase().collect::<String>() + cs.as_str(),
        None => String::new(),
    }
}

/// 蛇形 → 帕斯卡（`reserve_stock` → `ReserveStock`）。
pub fn pascal_case(name: &str) -> String {
    name.split('_')
        .filter(|s| !s.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join("")
}

/// 生成 App 结构体、Entity 实现与 rule 函数。
/// 取调用表达式的被调名（`F()` 的 callee 可能是 `Ident` 或单段 `Path`）。
fn callee_name(callee: &Expr) -> Option<String> {
    match callee {
        Expr::Ident(name) => Some(name.clone()),
        Expr::Path { segments } if segments.len() == 1 => segments.first().cloned(),
        _ => None,
    }
}

/// 生成全部 `function` 的 Rust 函数。
pub fn generate_functions(hir: &HirProgram) -> String {
    let mut out = String::new();
    let names: std::collections::HashSet<String> =
        hir.functions.iter().map(|f| f.name.clone()).collect();
    for f in &hir.functions {
        out.push_str(&generate_function(hir, f, &names));
    }
    out
}

/// 生成单个 function（纯计算：无 ctx、无快照、无事务）。
fn generate_function(
    hir: &HirProgram,
    f: &crate::hir::HirFunction,
    function_names: &std::collections::HashSet<String>,
) -> String {
    let mut out = String::new();
    let fn_name = snake(&f.name);
    let ret = match &f.return_type {
        Some(t) => rust_type_name(hir, t),
        None => "()".to_string(),
    };
    let is_result = ret.starts_with("Result<");
    let _ = writeln!(out, "pub fn {}(", fn_name);
    for p in &f.params {
        let _ = writeln!(out, "    {}: {},", p.name, rust_type_name(hir, &p.ty));
    }
    let _ = writeln!(out, ") -> {} {{", ret);

    let ctx = CodegenCtx {
        hir,
        rule_name: f.name.clone(),
        param_types: f
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect(),
        error_type: result_error_type(hir, f.return_type.as_deref()),
        option_bindings: std::collections::HashSet::new(),
        function_names: function_names.clone(),
        exit_label: if is_result {
            Some("'heng_fn".to_string())
        } else {
            None
        },
        in_transaction: false,
    };
    let params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();

    // ---- requires 断言 ----
    let intervals = crate::analysis::hir_param_intervals(hir, &f.params);
    for req in &f.contract.requires {
        let head = format!("function {} requires violated: {}", f.name, req.text);
        let context = fn_context(&f.name, "requires", &params);
        let cmp = match &req.comparison {
            Some(c) => c,
            None => {
                let _ = writeln!(
                    out,
                    "    crate::runtime::assert_or_panic(false, {:?}, &{});",
                    head, context
                );
                continue;
            }
        };
        let verdict = crate::analysis::classify(cmp, &intervals);
        if verdict == crate::analysis::Verdict::Runtime {
            let _ = writeln!(
                out,
                "    crate::runtime::assert_or_panic({}, {:?}, &{});",
                gen_expr(&ctx, &comparison_to_expr(cmp)),
                head,
                context
            );
        }
    }

    // ---- impl 体 ----
    // 返回 `Result` 的 function 用带标签的块形成统一结果出口：提前 `return` / `raise`
    // 先落到出口再执行失败契约；成功契约留在块内尾部，保持局部变量可见。
    if is_result {
        out.push_str(&format!("    let __result: {} = 'heng_fn: {{\n", ret));
        let (body_stmts, tail) =
            if matches!(f.body.last(), Some(Stmt::Return { value: Some(_), .. })) {
                let mut v = f.body.clone();
                let tail_expr = match v.last_mut() {
                    Some(Stmt::Return {
                        value: Some(val), ..
                    }) => {
                        let e = val.clone();
                        v.pop();
                        Some(e)
                    }
                    _ => None,
                };
                (gen_block(&ctx, &v, 2), tail_expr)
            } else {
                (gen_block(&ctx, &f.body, 2), None)
            };
        out.push_str(&body_stmts);

        let tail_expr = match &tail {
            Some(e) => Some(gen_expr(&ctx, e)),
            None => ok_type_from_return(hir, f.return_type.as_deref())
                .map(|t| format!("Ok({})", zero_value(hir, &t))),
        };
        match tail_expr {
            Some(expr) => {
                out.push_str(&format!("        let __tail = {};\n", expr));
                for ens in &f.contract.ensures {
                    if ens.is_err_branch {
                        continue;
                    }
                    let body_text = match ens.text.split(" implies ").nth(1) {
                        Some(b) => b.trim(),
                        None => ens.text.trim(),
                    };
                    let body_text = replace_ident(body_text, "result", "__tail");
                    let head = format!("function {} ensures violated: {}", f.name, ens.text);
                    let context = fn_context(&f.name, "ensures", &params);
                    let expr = gen_expr(&ctx, &parse_expr_text(&body_text));
                    let _ = writeln!(out, "        if __tail.is_ok() {{");
                    let _ = writeln!(
                        out,
                        "            crate::runtime::assert_or_panic({}, {:?}, &{});",
                        expr, head, context
                    );
                    out.push_str("        }\n");
                }
                out.push_str("        break 'heng_fn __tail;\n");
            }
            None => out.push_str("        todo!()\n"),
        }
        out.push_str("    };\n");

        // 失败契约在统一出口执行（此时 `__result` 是返回前的最终结果）。
        for ens in &f.contract.ensures {
            if !ens.is_err_branch {
                continue;
            }
            let body_text = match ens.text.split(" implies ").nth(1) {
                Some(b) => b.trim(),
                None => ens.text.trim(),
            };
            let body_text = replace_ident(body_text, "result", "__result");
            let head = format!("function {} ensures violated: {}", f.name, ens.text);
            let context = fn_context(&f.name, "ensures", &params);
            let expr = gen_expr(&ctx, &parse_expr_text(&body_text));
            let _ = writeln!(out, "    if __result.is_err() {{");
            let _ = writeln!(
                out,
                "        crate::runtime::assert_or_panic({}, {:?}, &{});",
                expr, head, context
            );
            out.push_str("    }\n");
        }
        out.push_str("    __result\n");
    } else {
        let (body_stmts, tail) =
            if matches!(f.body.last(), Some(Stmt::Return { value: Some(_), .. })) {
                let mut v = f.body.clone();
                let tail_expr = match v.last_mut() {
                    Some(Stmt::Return {
                        value: Some(val), ..
                    }) => {
                        let e = val.clone();
                        v.pop();
                        Some(e)
                    }
                    _ => None,
                };
                (gen_block(&ctx, &v, 1), tail_expr)
            } else {
                (gen_block(&ctx, &f.body, 1), None)
            };
        out.push_str(&body_stmts);
        let mut result_ready = false;
        match &tail {
            Some(e) if ret != "()" => {
                out.push_str(&format!("    let __result = {};\n", gen_expr(&ctx, e)));
                result_ready = true;
            }
            Some(_) => out.push_str("    todo!()\n"),
            None if ret != "()" => out.push_str("    todo!()\n"),
            None => {}
        }

        // ---- ensures 断言（非 Result：无成功/失败分支，直接断言）----
        for ens in &f.contract.ensures {
            if ens.is_err_branch {
                continue;
            }
            let body_text = match ens.text.split(" implies ").nth(1) {
                Some(b) => b.trim(),
                None => ens.text.trim(),
            };
            let body_text = replace_ident(body_text, "result", "__result");
            let head = format!("function {} ensures violated: {}", f.name, ens.text);
            let context = fn_context(&f.name, "ensures", &params);
            let expr = gen_expr(&ctx, &parse_expr_text(&body_text));
            let _ = writeln!(
                out,
                "    crate::runtime::assert_or_panic({}, {:?}, &{});",
                expr, head, context
            );
        }

        if result_ready && ret != "()" {
            out.push_str("    __result\n");
        }
    }
    out.push_str("}\n\n");
    out
}

/// 按**完整标识符**边界替换名字（避免 `result` 误伤 `result_ok` 这类标识符）。
fn replace_ident(text: &str, from: &str, to: &str) -> String {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = text;
    while let Some(pos) = rest.find(from) {
        let before_ok = pos == 0 || !is_ident(rest[..pos].chars().last().unwrap_or(' '));
        let after_idx = pos + from.len();
        let after_ok =
            after_idx >= rest.len() || !is_ident(rest[after_idx..].chars().next().unwrap_or(' '));
        if before_ok && after_ok {
            out.push_str(&rest[..pos]);
            out.push_str(to);
            rest = &rest[after_idx..];
        } else {
            let cut = pos + from.len();
            out.push_str(&rest[..cut]);
            rest = &rest[cut..];
        }
    }
    out.push_str(rest);
    out
}

/// function 断言失败的上下文串：`function=<名字> phase=<阶段>`（带参数值）。
fn fn_context(name: &str, phase: &str, params: &[String]) -> String {
    let head = format!("function={} phase={}", name, phase);
    if params.is_empty() {
        format!("format!({:?})", head)
    } else {
        let items: Vec<String> = params.iter().map(|p| format!("&{}", p)).collect();
        format!(
            "format!({:?}, ({},))",
            format!("{} params={{:?}}", head),
            items.join(", ")
        )
    }
}

/// `Result<T, E>` 的错误类型名。
fn result_error_type(hir: &HirProgram, return_type: Option<&str>) -> String {
    let text = match return_type {
        Some(t) => t.trim(),
        None => return String::new(),
    };
    let inner = match text
        .strip_prefix("Result<")
        .and_then(|s| s.strip_suffix('>'))
    {
        Some(i) => i,
        None => return String::new(),
    };
    match inner.rsplit_once(',') {
        Some((_, e)) => rust_type_name(hir, e.trim()),
        None => String::new(),
    }
}

/// `Result<T, E>` 的 Ok 类型名（非 Result 返回 None）。
fn ok_type_from_return(hir: &HirProgram, return_type: Option<&str>) -> Option<String> {
    let text = return_type?.trim();
    let inner = text.strip_prefix("Result<")?.strip_suffix('>')?;
    let (ok, _) = inner.rsplit_once(',')?;
    Some(rust_type_name(hir, ok.trim()))
}

pub fn generate_rules(hir: &HirProgram) -> String {
    let mut out = String::new();

    // ---- App：持有后端与各实体的表 ----
    out.push_str("pub struct App {\n");
    out.push_str(
        "    pub backend: std::sync::Arc<std::sync::Mutex<dyn crate::runtime::Backend>>,\n",
    );
    for s in &hir.schemas {
        let _ = writeln!(
            out,
            "    pub {}: crate::runtime::Table<{}>,",
            snake(&s.entity),
            schema_struct_name(&s.entity)
        );
    }
    out.push_str("    pub outbox: Vec<crate::runtime::OutboxEvent>,\n");
    out.push_str("}\n\n");

    out.push_str("impl App {\n    pub fn new(backend: std::sync::Arc<std::sync::Mutex<dyn crate::runtime::Backend>>) -> Self {\n        App {\n");
    out.push_str("            backend: std::sync::Arc::clone(&backend),\n");
    for s in &hir.schemas {
        let _ = writeln!(
            out,
            "            {}: crate::runtime::Table::new(std::sync::Arc::clone(&backend), \"{}\", {}::to_values, {}::from_values),",
            snake(&s.entity),
            s.entity,
            schema_struct_name(&s.entity),
            schema_struct_name(&s.entity)
        );
    }
    out.push_str("            outbox: Vec::new(),\n        }\n    }\n}\n\n");

    // ---- Entity 实现 ----
    for s in &hir.schemas {
        let row = schema_struct_name(&s.entity);
        let _ = writeln!(out, "impl crate::runtime::Entity for {} {{", row);
        let key_field = s
            .fields
            .iter()
            .find(|f| f.name == "id")
            .or_else(|| s.fields.first());
        match key_field {
            Some(f) => {
                let ty = rust_type_name(hir, &f.ty);
                if ty.ends_with("Id") {
                    let _ = writeln!(
                        out,
                        "    fn key(&self) -> i64 {{ self.{}.get() as i64 }}",
                        f.name
                    );
                } else {
                    let _ = writeln!(out, "    fn key(&self) -> i64 {{ self.{} as i64 }}", f.name);
                }
            }
            None => out.push_str("    fn key(&self) -> i64 { 0 }\n"),
        }
        match s.fields.iter().find(|f| f.name == "version") {
            Some(f) => {
                let _ = writeln!(out, "    fn version(&self) -> i64 {{ self.{} }}", f.name);
            }
            None => out.push_str("    fn version(&self) -> i64 { 0 }\n"),
        }
        out.push_str("}\n\n");
    }

    // ---- rule 函数 ----
    for r in &hir.rules {
        out.push_str(&generate_rule(hir, r));
    }
    out
}

/// 生成单个 rule 的 ctx 结构体与函数。
fn generate_rule(hir: &HirProgram, r: &HirRule) -> String {
    let mut out = String::new();
    let fn_name = snake(&r.name);
    let ctx_name = format!("{}Ctx", pascal_case(&fn_name));

    // ctx 只暴露 effects 声明过的表（纵深防御）。
    let mut tables: Vec<String> = Vec::new();
    for e in &r.effects {
        if e.kind == "read" || e.kind == "write" {
            if let Some(entity) = e.target.strip_prefix("db.") {
                let entity = entity.to_string();
                if !tables.contains(&entity) {
                    tables.push(entity);
                }
            }
        }
    }
    let emits = r.effects.iter().any(|e| e.kind == "emit");

    let has_fields = !tables.is_empty() || emits;
    if has_fields {
        let _ = writeln!(out, "pub struct {}<'a> {{", ctx_name);
    } else {
        let _ = writeln!(out, "pub struct {} {{", ctx_name);
    }
    out.push_str("    backend: std::sync::Arc<std::sync::Mutex<dyn crate::runtime::Backend>>,\n");
    for t in &tables {
        let _ = writeln!(
            out,
            "    {}: &'a mut crate::runtime::Table<{}>,",
            snake(t),
            schema_struct_name(t)
        );
    }
    if emits {
        out.push_str("    outbox: &'a mut Vec<crate::runtime::OutboxEvent>,\n");
    }
    out.push_str("}\n\n");

    if has_fields {
        let _ = writeln!(out, "impl<'a> {}<'a> {{", ctx_name);
    } else {
        let _ = writeln!(out, "impl {} {{", ctx_name);
    }
    if has_fields {
        let _ = writeln!(out, "    pub fn new(app: &'a mut App) -> Self {{");
    } else {
        let _ = writeln!(out, "    pub fn new(app: &mut App) -> Self {{");
    }
    let _ = writeln!(out, "        {} {{", ctx_name);
    out.push_str("            backend: std::sync::Arc::clone(&app.backend),\n");
    for t in &tables {
        let _ = writeln!(out, "            {}: &mut app.{},", snake(t), snake(t));
    }
    if emits {
        out.push_str("            outbox: &mut app.outbox,\n");
    }
    out.push_str("        }\n    }\n");
    for t in &tables {
        let _ = writeln!(
            out,
            "    pub fn {}(&mut self) -> &mut crate::runtime::Table<{}> {{ self.{} }}",
            snake(t),
            schema_struct_name(t),
            snake(t)
        );
    }
    if emits {
        out.push_str(
            "    pub fn outbox(&mut self) -> &mut Vec<crate::runtime::OutboxEvent> { self.outbox }\n",
        );
    }
    // 提交 / 回滚：覆盖 ctx 能触及的全部表。
    // 为 rule 涉及的状态生成跃迁守卫方法。
    for (state_name, edges) in &state_guards(hir, r) {
        let pairs: Vec<String> = edges
            .iter()
            .map(|(f, t)| format!("(\"{}\", \"{}\")", f, t))
            .collect();
        let _ = writeln!(
            out,
            "    pub fn transition_{}(&mut self, cur: {}, next: {}, expected_version: Option<i64>) -> Result<(), String> {{",
            snake(state_name),
            state_name,
            state_name
        );
        out.push_str("        let _ = expected_version;\n");
        let _ = writeln!(
            out,
            "        let allowed: &[(&str, &str)] = &[{}];",
            pairs.join(", ")
        );
        out.push_str("        let from = format!(\"{:?}\", cur);\n");
        out.push_str("        let to = format!(\"{:?}\", next);\n");
        out.push_str(
            "        if let Err(e) = crate::runtime::transition_guard(&from, &to, allowed) {\n",
        );
        out.push_str("            panic!(\"{}\", e);\n");
        out.push_str("        }\n");
        out.push_str("        Ok(())\n    }\n");
    }
    out.push_str(
        "    pub fn begin(&mut self) -> Result<(), crate::runtime::DbError> { self.backend.lock().unwrap().begin() }\n",
    );
    out.push_str(
        "    pub fn commit(&mut self) -> Result<(), crate::runtime::DbError> { self.backend.lock().unwrap().commit() }\n",
    );
    out.push_str(
        "    pub fn rollback(&mut self) -> Result<(), crate::runtime::DbError> { self.backend.lock().unwrap().rollback() }\n",
    );
    out.push_str("}\n\n");

    // ---- 函数签名 ----
    let ret = match &r.return_type {
        Some(t) => rust_type_name(hir, t),
        None => "()".to_string(),
    };
    if has_fields {
        let _ = writeln!(out, "pub fn {}<'a>(", fn_name);
        let _ = writeln!(out, "    ctx: &mut {}<'a>,", ctx_name);
    } else {
        let _ = writeln!(out, "pub fn {}(", fn_name);
        let _ = writeln!(out, "    ctx: &mut {},", ctx_name);
    }
    for p in &r.params {
        let _ = writeln!(out, "    {}: {},", p.name, rust_type_name(hir, &p.ty));
    }
    let _ = writeln!(out, ") -> {} {{", ret);

    let ctx = CodegenCtx {
        hir,
        rule_name: r.name.clone(),
        param_types: r
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect(),
        error_type: error_type_of(hir, r),
        option_bindings: r.context.iter().map(|c| c.name.clone()).collect(),
        function_names: hir.functions.iter().map(|f| f.name.clone()).collect(),
        exit_label: if ret.starts_with("Result<") {
            Some("'heng_rule".to_string())
        } else {
            None
        },
        in_transaction: false,
    };

    // ---- requires 断言（仅 Runtime 类需要运行时断言）----
    let intervals = crate::analysis::hir_param_intervals(hir, &r.params);
    for req in &r.contract.requires {
        let cmp = match &req.comparison {
            Some(c) => c,
            None => {
                out.push_str(&format!(
                    "    crate::runtime::assert_or_panic(false, \"requires violated: {}\", &{});\n",
                    req.text,
                    ctx_context(r, "requires", &param_names(r), &[])
                ));
                continue;
            }
        };
        let verdict = crate::analysis::classify(cmp, &intervals);
        if verdict == crate::analysis::Verdict::Runtime {
            out.push_str(&format!(
                "    crate::runtime::assert_or_panic({}, \"requires violated: {}\", &{});\n",
                gen_expr(&ctx, &comparison_to_expr(cmp)),
                req.text,
                ctx_context(r, "requires", &param_names(r), &[])
            ));
        }
    }

    // ---- context 读取 ----
    for c in &r.context {
        if let Some(entity) = &c.entity {
            // 键来自读取调用的实参（`db.Sku.get(sku_id)` → `sku_id`）。
            let key = c
                .args
                .first()
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| "0".to_string());
            let _ = writeln!(
                out,
                "    let {}: Option<{}> = ctx.{}().get({}).ok().flatten();",
                c.name,
                schema_struct_name(entity),
                snake(entity),
                key_as_i64(&ctx, &key)
            );
            // 快照副本：impl 体里的 `match` 会消耗掉 Option，ensures 仍需引用 before 值。
            let _ = writeln!(out, "    let __snap_{} = {}.clone();", c.name, c.name);
        }
    }

    // ---- checks 断言 ----
    for check in &r.contract.checks {
        out.push_str(&format!(
            "    crate::runtime::assert_or_panic({}, \"check violated: {}\", &{});\n",
            gen_expr(&ctx, &parse_expr_text(check)),
            check,
            ctx_context(r, "checks", &[], &snapshot_names(r))
        ));
    }

    // ---- impl 体 ----
    // 返回 `Result` 的 rule 用带标签的块形成统一结果出口：`return` / `raise` /
    // `on_abort` 的返回都先落到出口；成功契约留在块内尾部（局部变量可见），
    // 失败契约在出口执行（重读实际状态）。
    let is_result = ret.starts_with("Result<");
    let mut result_binding: Option<String> = None;
    let mut fallback_tail: Option<String> = None;
    if is_result {
        out.push_str(&format!("    let __result: {} = 'heng_rule: {{\n", ret));
        let (body_stmts, tail) =
            if matches!(r.body.last(), Some(Stmt::Return { value: Some(_), .. })) {
                let mut v = r.body.clone();
                let tail_expr = match v.last_mut() {
                    Some(Stmt::Return {
                        value: Some(val), ..
                    }) => {
                        let e = val.clone();
                        v.pop();
                        Some(e)
                    }
                    _ => None,
                };
                (gen_block(&ctx, &v, 2), tail_expr)
            } else {
                (gen_block(&ctx, &r.body, 2), None)
            };
        out.push_str(&body_stmts);

        let tail_expr = match &tail {
            Some(e) => Some(gen_expr(&ctx, e)),
            None => ok_type_of(hir, r).map(|t| format!("Ok({})", zero_value(hir, &t))),
        };
        match tail_expr {
            Some(expr) => {
                out.push_str(&format!("        let __tail = {};\n", expr));
                for ens in &r.contract.ensures {
                    if ens.is_err_branch {
                        continue;
                    }
                    if let Some(text) = rewrite_ensures(hir, r, &ens.text) {
                        out.push_str("        if __tail.is_ok() {\n");
                        out.push_str(&format!(
                            "            crate::runtime::assert_or_panic({}, \"ensures violated: {}\", &{});\n",
                            text,
                            ens.text,
                            ctx_context(r, "ensures", &[], &snapshot_names(r))
                        ));
                        out.push_str("        }\n");
                    }
                }
                out.push_str("        break 'heng_rule __tail;\n");
            }
            None => out.push_str("        todo!()\n"),
        }
        out.push_str("    };\n");
        result_binding = Some(String::new());
    } else {
        // 末条 `return X;` 改写成尾表达式 `X`（放在 ensures 之后）。
        let (body_stmts, tail) =
            if matches!(r.body.last(), Some(Stmt::Return { value: Some(_), .. })) {
                let mut v = r.body.clone();
                let tail_expr = match v.last_mut() {
                    Some(Stmt::Return {
                        value: Some(val), ..
                    }) => {
                        let e = val.clone();
                        v.pop();
                        Some(e)
                    }
                    _ => None,
                };
                (gen_block(&ctx, &v, 1), tail_expr)
            } else {
                (gen_block(&ctx, &r.body, 1), None)
            };
        out.push_str(&body_stmts);
        match &tail {
            Some(e) => {
                if ret == "()" {
                    // 未声明返回类型却返回值：无法推断错误类型，交给前端检查。
                    fallback_tail = Some(
                        "    // 警告: rule 未声明返回类型却返回了值\n    todo!()\n".to_string(),
                    );
                } else {
                    out.push_str(&format!("    let __result = {};\n", gen_expr(&ctx, e)));
                    result_binding = Some(String::new());
                }
            }
            None => {
                if ret != "()" {
                    // 函数体没有以 return 结尾：按返回类型给出零值（前端可另行提示）。
                    match ok_type_of(hir, r) {
                        Some(t) => {
                            out.push_str(&format!(
                                "    // 警告: rule 未显式返回，生成零值\n    let __result = Ok({});\n",
                                zero_value(hir, &t)
                            ));
                            result_binding = Some(String::new());
                        }
                        None => fallback_tail = Some("    todo!()\n".to_string()),
                    }
                }
            }
        }
    }

    // ---- 失败分支 ensures ----
    // 状态取统一出口处的实际持久化值：重读实体，而不是复用写调用的参数。
    if is_result {
        for ens in &r.contract.ensures {
            if !ens.is_err_branch {
                continue;
            }
            match rewrite_err_ensures(hir, r, &ens.text) {
                Some(code) => {
                    out.push_str("    if __result.is_err() {\n");
                    for read in &code.reads {
                        out.push_str(read);
                    }
                    let assertion = format!(
                        "crate::runtime::assert_or_panic({}, \"ensures violated: {}\", &{});\n",
                        code.expr, ens.text, code.context
                    );
                    if code.before_guards.is_empty() {
                        out.push_str(&format!("        {}", assertion));
                    } else {
                        // 前状态不存在时无所谓“保持”，失败契约视为空真。
                        let guards: Vec<String> = code
                            .before_guards
                            .iter()
                            .map(|s| format!("{}.is_some()", s))
                            .collect();
                        out.push_str(&format!("        if {} {{\n", guards.join(" && ")));
                        out.push_str(&format!("            {}", assertion));
                        out.push_str("        }\n");
                    }
                    out.push_str("    }\n");
                }
                None => {
                    // 静态检查（E401/E405）本应拦住：这里显式失败，绝不静默跳过。
                    out.push_str(&format!(
                        "    compile_error!(\"ensures 不可验证: {}\");\n",
                        ens.text.replace('"', "'")
                    ));
                }
            }
        }
    }

    // ---- 成功分支 ensures（非 Result；Result 已在块内尾部分支处理）----
    if !is_result {
        for ens in &r.contract.ensures {
            if ens.is_err_branch {
                continue;
            }
            if let Some(text) = rewrite_ensures(hir, r, &ens.text) {
                out.push_str(&format!(
                    "    crate::runtime::assert_or_panic({}, \"ensures violated: {}\", &{});\n",
                    text,
                    ens.text,
                    ctx_context(r, "ensures", &[], &snapshot_names(r))
                ));
            }
        }
    }

    // ---- 返回 ----
    if let Some(code) = fallback_tail {
        out.push_str(&code);
    } else if result_binding.is_some() && ret != "()" {
        out.push_str("    __result\n");
    }

    out.push_str("}\n\n");
    out
}

/// 把比较式转成表达式（用于 requires 断言）。
fn comparison_to_expr(cmp: &crate::ast::Comparison) -> Expr {
    let lhs = match &cmp.lhs {
        crate::ast::Operand::Ident(n) => Expr::Ident(n.clone()),
        crate::ast::Operand::Literal(n) => Expr::IntLiteral(*n),
        crate::ast::Operand::Unsupported => Expr::IntLiteral(0),
    };
    let rhs = match &cmp.rhs {
        crate::ast::Operand::Ident(n) => Expr::Ident(n.clone()),
        crate::ast::Operand::Literal(n) => Expr::IntLiteral(*n),
        crate::ast::Operand::Unsupported => Expr::IntLiteral(0),
    };
    Expr::Binary {
        op: match cmp.op {
            crate::ast::CmpOp::Ge => crate::expr::BinOp::Ge,
            crate::ast::CmpOp::Le => crate::expr::BinOp::Le,
            crate::ast::CmpOp::Gt => crate::expr::BinOp::Gt,
            crate::ast::CmpOp::Lt => crate::expr::BinOp::Lt,
            crate::ast::CmpOp::Eq => crate::expr::BinOp::Eq,
            crate::ast::CmpOp::Ne => crate::expr::BinOp::Ne,
        },
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
    }
}

/// 把文本形式的表达式解析为 AST（用于 checks / ensures）。
fn parse_expr_text(text: &str) -> Expr {
    let tokens = crate::lexer::Lexer::new(text).tokenize();
    let mut p = crate::parser::Parser::new(tokens);
    p.parse_expr().unwrap_or(Expr::IntLiteral(0))
}

/// 重写 ensures 表达式：把 `X_after.field` 换成对应写调用的实参。
///
/// 返回 `None` 表示该 ensures 无法静态重写（例如引用了未知实体），
/// 此时不生成断言（前端 E401/E405 会报出来）。
fn rewrite_ensures(hir: &HirProgram, r: &HirRule, text: &str) -> Option<String> {
    // `result.is_ok() implies <expr>` → 只检查 `<expr>`
    let body = match text.split(" implies ").nth(1) {
        Some(b) => b.trim(),
        None => text.trim(),
    };
    // 找出 after 引用并替换。
    let mut rewritten = body.to_string();
    for c in &r.context {
        let base = match c.name.strip_suffix("_before") {
            Some(b) => b.to_string(),
            None => continue,
        };
        // `X_before` 是 Option：改用快照副本，并先解包再取字段。
        let before = format!("{}_before", base);
        let snap = format!("__snap_{}", before);
        rewritten = rewritten.replace(&before, &snap);
        rewritten = rewritten.replace(
            &format!("{}.", snap),
            &format!("{}.as_ref().unwrap().", snap),
        );
        let after = format!("{}_after", base);
        if !rewritten.contains(&after) {
            continue;
        }
        // 找到对应实体的写调用
        let entity = c.entity.clone()?;
        let calls = crate::checks::extract::collect_db_calls(&r.body);
        let call = calls.iter().find(|w| w.is_write && w.entity == entity)?;
        // 字段名 → 写调用的实参文本
        let arg_for = |field: &str| -> Option<String> {
            call.args
                .iter()
                .find(|(n, _)| n == field)
                .map(|(_, v)| v.clone())
        };
        // 替换 `X_after.field` 与 `X_after`
        let mut out = rewritten.clone();
        // 找出所有 `X_after.field` 形态
        let mut idx = 0;
        while let Some(pos) = out[idx..].find(&after) {
            let start = idx + pos;
            let mut end = start + after.len();
            let mut field: Option<String> = None;
            if out[end..].starts_with('.') {
                let rest = &out[end + 1..];
                let field_len = rest
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                if field_len > 0 {
                    field = Some(rest[..field_len].to_string());
                    end = end + 1 + field_len;
                }
            }
            let replacement = match &field {
                Some(f) => arg_for(f)?,
                None => arg_for("id").or_else(|| call.args.first().map(|(_, v)| v.clone()))?,
            };
            out = format!("{}{}{}", &out[..start], replacement, &out[end..]);
            idx = start + replacement.len();
        }
        rewritten = out;
    }
    let expr = parse_expr_text(&rewritten);
    let hir_ref = hir;
    let ctx = CodegenCtx {
        hir: hir_ref,
        rule_name: r.name.clone(),
        param_types: r
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect(),
        error_type: error_type_of(hir, r),
        option_bindings: r.context.iter().map(|c| c.name.clone()).collect(),
        function_names: hir.functions.iter().map(|f| f.name.clone()).collect(),
        exit_label: None,
        in_transaction: false,
    };
    Some(gen_expr(&ctx, &expr))
}

/// 失败分支 ensures 的生成结果：出口处重读实际状态的语句 + 断言表达式 + 上下文。
struct ErrEnsuresCode {
    reads: Vec<String>,
    expr: String,
    context: String,
    /// 引用的 before 快照；任一不存在时失败契约视为空真（没有可保持的前状态）。
    before_guards: Vec<String>,
}

/// 重写失败分支 ensures：`*_after` 不再由写调用参数合成，而是出口处重读的实际状态。
///
/// 返回 `None` 表示无法定位重读来源（静态检查 E401/E405 本应拦截）。
fn rewrite_err_ensures(hir: &HirProgram, r: &HirRule, text: &str) -> Option<ErrEnsuresCode> {
    let body = match text.split(" implies ").nth(1) {
        Some(b) => b.trim(),
        None => text.trim(),
    };
    let ctx = CodegenCtx {
        hir,
        rule_name: r.name.clone(),
        param_types: r
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect(),
        error_type: error_type_of(hir, r),
        option_bindings: r.context.iter().map(|c| c.name.clone()).collect(),
        function_names: hir.functions.iter().map(|f| f.name.clone()).collect(),
        exit_label: None,
        in_transaction: false,
    };
    let mut rewritten = body.to_string();
    let mut reads: Vec<String> = Vec::new();
    let mut after_bindings: Vec<String> = Vec::new();
    let mut before_guards: Vec<String> = Vec::new();
    for c in &r.context {
        let base = match c.name.strip_suffix("_before") {
            Some(b) => b.to_string(),
            None => continue,
        };
        // `X_before` 是 Option：改用快照副本，并先解包再取字段。
        let before = format!("{}_before", base);
        let snap = format!("__snap_{}", before);
        if rewritten.contains(&before) && !before_guards.contains(&snap) {
            before_guards.push(snap.clone());
        }
        rewritten = rewritten.replace(&before, &snap);
        rewritten = rewritten.replace(
            &format!("{}.", snap),
            &format!("{}.as_ref().unwrap().", snap),
        );
        let after = format!("{}_after", base);
        if !rewritten.contains(&after) {
            continue;
        }
        let entity = c.entity.clone()?;
        let binding = format!("__after_{}", base);
        rewritten = replace_after_refs(&rewritten, &after, &binding);
        if after_bindings.contains(&binding) {
            continue;
        }
        let key = c
            .args
            .first()
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "0".to_string());
        reads.push(format!(
            "        let {}: Option<{}> = match ctx.{}().get({}) {{\n            Ok(v) => v,\n            Err(e) => crate::runtime::contract_snapshot_failed(\"{}\", e),\n        }};\n",
            binding,
            schema_struct_name(&entity),
            snake(&entity),
            key_as_i64(&ctx, &key),
            r.name
        ));
        after_bindings.push(binding);
    }
    let expr = gen_expr(&ctx, &parse_expr_text(&rewritten));
    let context = if after_bindings.is_empty() {
        format!("format!(\"rule={} phase=ensures(err)\")", r.name)
    } else {
        let items: Vec<String> = after_bindings.iter().map(|b| format!("&{}", b)).collect();
        format!(
            "format!(\"rule={} phase=ensures(err) after={{:?}}\", ({}))",
            r.name,
            items.join(", ")
        )
    };
    Some(ErrEnsuresCode {
        reads,
        expr,
        context,
        before_guards,
    })
}

/// 把 `X_after.field` / `X_after` 替换成出口处重读的快照。
fn replace_after_refs(text: &str, after: &str, binding: &str) -> String {
    let mut out = text.to_string();
    let mut idx = 0;
    while let Some(pos) = out[idx..].find(after) {
        let start = idx + pos;
        let mut end = start + after.len();
        let mut field: Option<String> = None;
        if out[end..].starts_with('.') {
            let rest = &out[end + 1..];
            let field_len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            if field_len > 0 {
                field = Some(rest[..field_len].to_string());
                end = end + 1 + field_len;
            }
        }
        let replacement = match &field {
            Some(f) => format!("{}.as_ref().unwrap().{}", binding, f),
            None => format!("{}.as_ref().unwrap()", binding),
        };
        out = format!("{}{}{}", &out[..start], replacement, &out[end..]);
        idx = start + replacement.len();
    }
    out
}

/// runtime 源码（复制进生成项目，使生成项目零依赖）。
pub const RUNTIME_SOURCE: &str = include_str!("runtime.rs");

/// SQLite 后端源码（仅 `--db sqlite` 模式复制进生成项目）。
pub const RUNTIME_SQLITE_SOURCE: &str = include_str!("runtime_sqlite.rs");

/// PostgreSQL 后端源码（仅 `--db postgres` 模式复制进生成项目）。
pub const RUNTIME_PG_SOURCE: &str = include_str!("runtime_pg.rs");

/// HTTP/JSON 运行时源码（自包含 std 模块，复制进生成项目）。
pub const HTTP_SOURCE: &str = include_str!("runtime_http.rs");

/// 类型的默认��（用于演示入口的播种）。
fn default_value(hir: &HirProgram, ty: &str) -> String {
    // `Option<T>` 的默认值是 None。
    if ty.starts_with("Option<") {
        return "None".to_string();
    }
    let base = match ty.find('<') {
        Some(i) => &ty[..i],
        None => ty,
    };
    match base {
        "Int" | "UInt" | "Decimal" | "Timestamp" | "Duration" => "1".to_string(),
        "Bool" => "true".to_string(),
        "String" => "\"demo\".to_string()".to_string(),
        _ => {
            if let Some(t) = hir.types.iter().find(|t| t.name == base) {
                if matches!(t.kind, HirTypeKind::Id { .. }) {
                    return format!("{}::new(1)", base);
                }
                return "1".to_string();
            }
            if let Some(st) = hir.states.iter().find(|s| s.name == base) {
                return match st.variants.first() {
                    Some(v) => format!("{}::{}", base, v),
                    None => "0".to_string(),
                };
            }
            if let Some(e) = hir.enums.iter().find(|e| e.name == base) {
                return match e.variants.first() {
                    Some(v) => format!("{}::{}", base, v),
                    None => "0".to_string(),
                };
            }
            "0".to_string()
        }
    }
}

/// 生成演示入口：构造 App、播种数据、调用每个 rule、打印结果。
/// 生成 `seed`：往每张表插一行默认数据（内存后端的演示与自测用）。
pub fn generate_seed(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("pub fn seed(app: &mut App) {\n");
    for s in &hir.schemas {
        let row = schema_struct_name(&s.entity);
        let fields: Vec<String> = s
            .fields
            .iter()
            .map(|f| format!("{}: {}", f.name, default_value(hir, &f.ty)))
            .collect();
        let _ = writeln!(
            out,
            "    let _ = app.{}.insert({} {{ {} }});",
            snake(&s.entity),
            row,
            fields.join(", ")
        );
    }
    // 播种完成后提交，避免后续 rule 的回滚把种子数据也撤销。
    out.push_str("    if let Err(e) = app.backend.lock().unwrap().commit() {\n");
    out.push_str("        crate::runtime::transaction_backend_failed(\"seed\", \"commit\", e);\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out
}

pub fn generate_entry(hir: &HirProgram, db_mode: &str) -> String {
    let mut out = String::new();
    out.push_str("pub fn run_demo() {\n");
    let backend_expr = if db_mode == "sqlite" {
        "std::sync::Arc::new(std::sync::Mutex::new(crate::runtime_sqlite::SqliteBackend::new(&std::env::var(\"HENG_DB_PATH\").unwrap_or_else(|_| \"heng.db\".to_string()), schema()).unwrap())) as std::sync::Arc<std::sync::Mutex<dyn crate::runtime::Backend>>"
    } else if db_mode == "postgres" {
        "std::sync::Arc::new(std::sync::Mutex::new(crate::runtime_pg::PgBackend::new(&std::env::var(\"HENG_PG_URL\").unwrap_or_else(|_| \"host=localhost port=55432 user=postgres password=heng dbname=heng\".to_string()), schema()).unwrap())) as std::sync::Arc<std::sync::Mutex<dyn crate::runtime::Backend>>"
    } else {
        "std::sync::Arc::new(std::sync::Mutex::new(crate::runtime::MemoryBackend::new(schema()))) as std::sync::Arc<std::sync::Mutex<dyn crate::runtime::Backend>>"
    };
    let _ = writeln!(out, "    let backend = {};", backend_expr);
    out.push_str("    let mut app = App::new(backend);\n");
    out.push_str("    seed(&mut app);\n");
    for r in &hir.rules {
        let fn_name = snake(&r.name);
        let ctx_name = format!("{}Ctx", pascal_case(&fn_name));
        let args: Vec<String> = r.params.iter().map(|p| default_value(hir, &p.ty)).collect();
        let _ = writeln!(out, "    {{");
        let _ = writeln!(out, "        let mut ctx = {}::new(&mut app);", ctx_name);
        let arg_list = if args.is_empty() {
            String::new()
        } else {
            format!(", {}", args.join(", "))
        };
        let _ = writeln!(
            out,
            "        let result = {}(&mut ctx{});",
            fn_name, arg_list
        );
        let _ = writeln!(
            out,
            "        println!(\"rule {} => {{:?}}\", result);",
            r.name
        );
        let _ = writeln!(out, "    }}");
    }
    for s in &hir.schemas {
        let _ = writeln!(
            out,
            "    println!(\"{}: {{:?}}\", app.{}.rows().unwrap());",
            s.entity,
            snake(&s.entity)
        );
    }
    out.push_str("}\n");
    out
}

/// 转义 Rust 字符串字面量中的反斜杠与引号。
fn escape_quotes(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 转义 Rust 格式串中的花括号（`{` → `{{`，`}` → `}}`）。
fn escape_braces(s: &str) -> String {
    s.replace('{', "{{").replace('}', "}}")
}

/// 生成一行 `println!`。
///
/// 整条消息是**一个字面量**（不是格式串 + 参数），因此其中的花括号必须转义，
/// 否则生成的 Rust 代码会把它当成格式占位符而编译失败。
fn gen_println(out: &mut String, text: &str) {
    out.push_str("    println!(\"");
    out.push_str(&escape_braces(&escape_quotes(text)));
    out.push_str("\");\n");
}

/// 生成打印 API 目录的函数（编译期已知的常量列表）。
pub fn generate_api_printer(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("pub fn print_api() {\n");
    gen_println(&mut out, "=== Heng API 目录 ===");
    for t in &hir.types {
        gen_println(&mut out, &format!("  type {}", t.name));
    }
    for s in &hir.states {
        gen_println(
            &mut out,
            &format!("  state {} {{ {} }}", s.name, s.variants.join(", ")),
        );
    }
    for e in &hir.enums {
        gen_println(
            &mut out,
            &format!("  enum {} {{ {} }}", e.name, e.variants.join(", ")),
        );
    }
    for s in &hir.schemas {
        let fields: Vec<String> = s
            .fields
            .iter()
            .map(|f| format!("{}: {}", f.name, f.ty))
            .collect();
        gen_println(
            &mut out,
            &format!("  schema {} {{ {} }}", s.entity, fields.join(", ")),
        );
    }
    for r in &hir.rules {
        let params: Vec<String> = r
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.ty))
            .collect();
        gen_println(
            &mut out,
            &format!("  rule {}({})", r.name, params.join(", ")),
        );
    }
    out.push_str("}\n");
    out
}

// ---------- HTTP 服务层（service 块） ----------

/// JSON 值类别：决定参数怎么从 HTTP 输入取、结果怎么序列化回 JSON。
#[derive(Debug, Clone)]
enum JsonKind {
    Int,
    Float,
    Text,
    Bool,
    /// 领域 ID（Rust 侧是 newtype）。
    Id(String),
    /// 枚举或状态（Rust 侧是 enum）。
    Enum(String, Vec<String>),
    /// schema 行（Rust 侧是结构体）。
    Row(Vec<(String, JsonKind)>),
    Option(Box<JsonKind>),
    Unsupported,
}

/// 参数来源。
enum BindSource {
    /// 路径占位符（索引）。
    Path(usize),
    Query,
    Body,
}

/// 生成 HTTP 服务层代码（路由表 + 每条路由的处理器 + `Dispatch` 实现）。
pub fn generate_service(hir: &HirProgram) -> String {
    generate_service_with_hooks(hir, false)
}

/// 同上，但 `has_middleware` 为真时在匹配到路由后调用用户钩子 `crate::hooks::before_request`。
pub fn generate_service_with_hooks(hir: &HirProgram, has_middleware: bool) -> String {
    let mut out = String::new();
    if hir.services.is_empty() {
        return out;
    }
    out.push_str("// ---- HTTP 服务（由 service 块生成）----\n\n");

    // 路由表（给人看、给工具看）。
    out.push_str(
        "pub struct RouteInfo { pub method: &'static str, pub path: &'static str, pub rule: &'static str }\n",
    );
    out.push_str("pub static ROUTES: &[RouteInfo] = &[\n");
    for s in &hir.services {
        for r in &s.routes {
            let _ = writeln!(
                out,
                "    RouteInfo {{ method: \"{}\", path: \"{}\", rule: \"{}\" }},",
                r.method, r.path, r.rule
            );
        }
    }
    out.push_str("];\n\n");

    // 公共辅助函数。
    out.push_str(
        "fn http_bad_request(msg: &str) -> crate::runtime_http::Response {\n    crate::runtime_http::Response::json(400, crate::runtime_http::error_body(\"BadRequest\", msg, None))\n}\n\n",
    );
    out.push_str(
        "fn http_not_found() -> crate::runtime_http::Response {\n    crate::runtime_http::Response::json(404, crate::runtime_http::error_body(\"NotFound\", \"没有匹配的路由\", None))\n}\n\n",
    );
    out.push_str(
        "fn http_refinement_violation(msg: &str) -> crate::runtime_http::Response {\n    crate::runtime_http::Response::json(422, crate::runtime_http::error_body(\"RefinementViolation\", msg, None))\n}\n\n",
    );
    out.push_str(
        "fn http_contract_panic(payload: Box<dyn std::any::Any + Send>) -> crate::runtime_http::Response {\n    let msg = if let Some(s) = payload.downcast_ref::<&str>() {\n        (*s).to_string()\n    } else if let Some(s) = payload.downcast_ref::<String>() {\n        s.clone()\n    } else {\n        \"未知 panic\".to_string()\n    };\n    let status = if msg.contains(\"requires violated\") {\n        422\n    } else if msg.contains(\"check violated\") {\n        409\n    } else {\n        500\n    };\n    crate::runtime_http::Response::json(status, crate::runtime_http::error_body(\"ContractViolation\", &msg, Some(&msg)))\n}\n\n",
    );

    // 类型绑定的辅助函数（只生成本工程用到的）。
    out.push_str(&gen_bind_helpers(hir));

    // 每条路由一个处理器。
    for s in &hir.services {
        for r in &s.routes {
            out.push_str(&generate_route_handler(hir, r));
        }
    }

    // Dispatch 实现：方法 + 路径分段匹配。
    out.push_str("impl crate::runtime_http::Dispatch for App {\n");
    out.push_str(
        "    fn dispatch(&mut self, req: &crate::runtime_http::Request) -> crate::runtime_http::Response {\n",
    );
    out.push_str(
        "        let segs: Vec<&str> = req.path.trim_start_matches('/').split('/').collect();\n",
    );
    for s in &hir.services {
        for r in &s.routes {
            let segments: Vec<&str> = r.path.split('/').skip(1).collect();
            let mut cond = format!(
                "req.method == \"{}\" && segs.len() == {}",
                r.method,
                segments.len()
            );
            for (i, seg) in segments.iter().enumerate() {
                if !seg.starts_with('{') {
                    cond.push_str(&format!(" && segs[{}] == \"{}\"", i, seg));
                }
            }
            let mut args = String::from("self, req");
            for (i, seg) in segments.iter().enumerate() {
                if seg.starts_with('{') {
                    args.push_str(&format!(", segs[{}]", i));
                }
            }
            let _ = writeln!(out, "        if {} {{", cond);
            if has_middleware {
                // 钩子：匹配到路由后、进入 rule 之前，可直接应答（如鉴权失败）。
                out.push_str(
                    "            if let Some(resp) = crate::hooks::before_request(req) { return resp; }\n",
                );
            }
            let _ = writeln!(
                out,
                "            return handle_{}({});",
                snake(&r.rule),
                args
            );
            out.push_str("        }\n");
        }
    }
    out.push_str("        http_not_found()\n    }\n}\n");
    out
}

/// 生成 HTTP 参数绑定的辅助函数。
///
/// 绑定逻辑放在辅助函数里（而不是内联 match），生成的代码更好读，
/// 也避免嵌套 `match match ... { } { }` 的解析歧义。
fn gen_bind_helpers(hir: &HirProgram) -> String {
    let mut out = String::new();
    let mut need_int = false;
    let mut need_float = false;
    let mut need_text = false;
    let mut need_bool = false;
    let mut ids: Vec<String> = Vec::new();
    let mut enums: Vec<(String, Vec<String>)> = Vec::new();

    for service in &hir.services {
        for route in &service.routes {
            let rule = match hir.rules.iter().find(|r| r.name == route.rule) {
                Some(r) => r,
                None => continue,
            };
            for p in &rule.params {
                collect_bind_kinds(
                    &json_kind_of(hir, &p.ty),
                    &mut need_int,
                    &mut need_float,
                    &mut need_text,
                    &mut need_bool,
                    &mut ids,
                    &mut enums,
                );
            }
        }
    }

    if need_int {
        out.push_str("fn __heng_bind_int(v: &crate::runtime_http::Json, name: &str) -> Result<i64, String> {\n    match v {\n        crate::runtime_http::Json::Int(n) => Ok(*n),\n        _ => Err(format!(\"参数 '{}' 需要整数\", name)),\n    }\n}\n\n");
    }
    if need_float {
        out.push_str("fn __heng_bind_float(v: &crate::runtime_http::Json, name: &str) -> Result<f64, String> {\n    match v {\n        crate::runtime_http::Json::Float(n) => Ok(*n),\n        _ => Err(format!(\"参数 '{}' 需要数字\", name)),\n    }\n}\n\n");
    }
    if need_text {
        out.push_str("fn __heng_bind_text(v: &crate::runtime_http::Json, name: &str) -> Result<String, String> {\n    match v {\n        crate::runtime_http::Json::Str(s) => Ok(s.to_string()),\n        _ => Err(format!(\"参数 '{}' 需要字符串\", name)),\n    }\n}\n\n");
    }
    if need_bool {
        out.push_str("fn __heng_bind_bool(v: &crate::runtime_http::Json, name: &str) -> Result<bool, String> {\n    match v {\n        crate::runtime_http::Json::Bool(b) => Ok(*b),\n        _ => Err(format!(\"参数 '{}' 需要布尔值\", name)),\n    }\n}\n\n");
    }
    for id in &ids {
        // 用占位符替换，避免手写 format! 的大括号转义。
        let tmpl = "#[allow(non_snake_case)]\nfn __heng_bind_id_@ID@(v: &crate::runtime_http::Json, name: &str) -> Result<@ID@, String> {\n    match v {\n        crate::runtime_http::Json::Str(s) => match s.parse::<u64>() {\n            Ok(x) => Ok(@ID@::new(x)),\n            Err(_) => Err(format!(\"参数 \'{}\' 不是合法 ID\", name)),\n        },\n        _ => Err(format!(\"参数 \'{}\' 需要字符串形式的 ID\", name)),\n    }\n}\n\n";
        out.push_str(&tmpl.replace("@ID@", id));
    }
    for (name, variants) in &enums {
        let tmpl = "#[allow(non_snake_case)]\nfn __heng_bind_enum_@NAME@(v: &crate::runtime_http::Json, name: &str) -> Result<@NAME@, String> {\n    match v {\n        crate::runtime_http::Json::Str(s) => match s.as_str() {\n@ARMS@            _ => Err(format!(\"参数 \'{}\' 不是合法取值\", name)),\n        },\n        _ => Err(format!(\"参数 \'{}\' 需要字符串\", name)),\n    }\n}\n\n";
        let mut arms = String::new();
        for v in variants {
            let _ = writeln!(arms, "            \"{}\" => Ok({}::{}),", v, name, v);
        }
        out.push_str(&tmpl.replace("@NAME@", name).replace("@ARMS@", &arms));
    }
    // 可选参数：null 或缺省 → None。
    out.push_str("fn __heng_bind_option<T, F>(v: &crate::runtime_http::Json, name: &str, f: F) -> Result<Option<T>, String>\nwhere\n    F: Fn(&crate::runtime_http::Json, &str) -> Result<T, String>,\n{\n    match v {\n        crate::runtime_http::Json::Null => Ok(None),\n        other => Ok(Some(f(other, name)?)),\n    }\n}\n\n");
    out
}

/// 收集一个参数类型需要的绑定辅助函数。
#[allow(clippy::too_many_arguments)]
fn collect_bind_kinds(
    kind: &JsonKind,
    need_int: &mut bool,
    need_float: &mut bool,
    need_text: &mut bool,
    need_bool: &mut bool,
    ids: &mut Vec<String>,
    enums: &mut Vec<(String, Vec<String>)>,
) {
    match kind {
        JsonKind::Int => *need_int = true,
        JsonKind::Float => *need_float = true,
        JsonKind::Text => *need_text = true,
        JsonKind::Bool => *need_bool = true,
        JsonKind::Id(name) => {
            if !ids.contains(name) {
                ids.push(name.clone());
            }
        }
        JsonKind::Enum(name, variants) => {
            if !enums.iter().any(|(n, _)| n == name) {
                enums.push((name.clone(), variants.clone()));
            }
        }
        JsonKind::Option(inner) => {
            collect_bind_kinds(
                inner, need_int, need_float, need_text, need_bool, ids, enums,
            );
        }
        _ => {}
    }
}

/// 生成一条路由的处理器。
fn generate_route_handler(hir: &HirProgram, route: &crate::hir::HirRoute) -> String {
    let mut out = String::new();
    let rule = match hir.rules.iter().find(|r| r.name == route.rule) {
        Some(r) => r,
        None => return out,
    };
    let fn_name = snake(&route.rule);
    let ctx_name = format!("{}Ctx", pascal_case(&fn_name));

    // 路径参数按下标编号。
    let mut path_index = 0usize;
    let mut path_params: Vec<(String, usize)> = Vec::new();
    for seg in route.path.split('/').skip(1) {
        if seg.starts_with('{') && seg.ends_with('}') {
            path_params.push((seg[1..seg.len() - 1].to_string(), path_index));
            path_index += 1;
        }
    }

    // 处理器签名。
    let mut sig = format!(
        "fn handle_{}(app: &mut App, req: &crate::runtime_http::Request",
        fn_name
    );
    for (_, idx) in &path_params {
        let _ = write!(sig, ", p{}: &str", idx);
    }
    sig.push_str(") -> crate::runtime_http::Response {\n");
    out.push_str(&sig);

    // 请求体（只有 body 参数才需要）。
    let needs_body = route
        .bindings
        .iter()
        .any(|b| b.source == crate::ast::BindingSource::Body);
    if needs_body {
        out.push_str("    let body_obj: &crate::runtime_http::Json = &match crate::runtime_http::parse_json(&String::from_utf8_lossy(&req.body)) {\n");
        out.push_str("        Ok(v) => v,\n");
        out.push_str("        Err(e) => return http_bad_request(&format!(\"请求体不是合法 JSON: {}\", e)),\n");
        out.push_str("    };\n");
        out.push_str("    if body_obj.as_obj().is_none() {\n");
        out.push_str("        return http_bad_request(\"请求体必须是 JSON 对象\");\n    }\n");
    }

    // 参数绑定与转换。
    for p in &rule.params {
        let kind = json_kind_of(hir, &p.ty);
        let rust_ty = rust_type_name(hir, &p.ty);
        // 来源：路径占位符 > 显式绑定。
        let source = match path_params.iter().find(|(n, _)| n == &p.name) {
            Some((_, idx)) => BindSource::Path(*idx),
            None => match route.bindings.iter().find(|b| b.name == p.name) {
                Some(b) => match b.source {
                    crate::ast::BindingSource::Path => {
                        // 显式 path 绑定但路径里没有占位符：取不到值。
                        let _ = writeln!(
                            out,
                            "    return http_bad_request(\"路径里没有占位符 '{}'\");",
                            p.name
                        );
                        continue;
                    }
                    crate::ast::BindingSource::Query => BindSource::Query,
                    crate::ast::BindingSource::Body => BindSource::Body,
                },
                None => {
                    let _ = writeln!(
                        out,
                        "    return http_bad_request(\"参数 '{}' 没有绑定来源\");",
                        p.name
                    );
                    continue;
                }
            },
        };
        // 先把输入取成一个 JSON 值，再交给类型专用的绑定函数。
        let src_var = format!("__src_{}", p.name);
        let source_expr = gen_source_expr(hir, &kind, &source, &p.name);
        let _ = writeln!(out, "    let {} = {};", src_var, source_expr);
        let bind = gen_bind_call(hir, &kind, &src_var, &p.name);
        let _ = writeln!(out, "    let {}: {} = match {} {{", p.name, rust_ty, bind);
        out.push_str("        Ok(v) => v,\n");
        out.push_str("        Err(e) => return http_bad_request(&e),\n    };\n");
        // 取值域（精炼类型）是契约的一部分：HTTP 边界必须校验。
        if let Some((min, max)) = refinement_bounds(hir, &p.ty) {
            let mut cond = String::new();
            if let Some(m) = min {
                let _ = write!(cond, "{} < {}", p.name, m);
            }
            if let Some(x) = max {
                if !cond.is_empty() {
                    cond.push_str(" || ");
                }
                let _ = write!(cond, "{} > {}", p.name, x);
            }
            if !cond.is_empty() {
                let _ = writeln!(
                    out,
                    "    if {} {{ return http_refinement_violation(\"参数 '{}' 违反类型取值域\"); }}",
                    cond, p.name
                );
            }
        }
    }

    // 调用 rule（捕获契约违约的 panic）。
    let args: Vec<String> = rule.params.iter().map(|p| p.name.clone()).collect();
    let _ = writeln!(
        out,
        "    let outcome = {{\n        let mut ctx = {}::new(app);\n        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {}(&mut ctx{})))\n    }};",
        ctx_name,
        fn_name,
        if args.is_empty() {
            String::new()
        } else {
            format!(", {}", args.join(", "))
        }
    );

    // 结果处理。
    let (ok_type, err_type) = result_types(&rule.return_type);
    match (ok_type, err_type) {
        (Some(ok), Some(err)) => {
            let kind = json_kind_of(hir, &ok);
            let json_expr = gen_json_value_expr(hir, &kind, "value");
            let _ = writeln!(
                out,
                "    match outcome {{\n        Ok(Ok(value)) => crate::runtime_http::Response::json(200, crate::runtime_http::json_to_string(&{})),\n        Ok(Err(err)) => {{",
                json_expr
            );
            out.push_str(&gen_error_mapping(hir, route, &err));
            out.push_str(
                "            crate::runtime_http::Response::json(status, crate::runtime_http::error_body(code, \"rule 返回错误\", None))\n        }\n        Err(payload) => http_contract_panic(payload),\n    }\n",
            );
        }
        (Some(ok), None) => {
            let kind = json_kind_of(hir, &ok);
            let json_expr = gen_json_value_expr(hir, &kind, "value");
            let _ = writeln!(
                out,
                "    match outcome {{\n        Ok(value) => crate::runtime_http::Response::json(200, crate::runtime_http::json_to_string(&{})),\n        Err(payload) => http_contract_panic(payload),\n    }}\n",
                json_expr
            );
        }
        (None, None) => {
            out.push_str(
                "    match outcome {\n        Ok(()) => crate::runtime_http::Response::json(200, crate::runtime_http::json_to_string(&crate::runtime_http::Json::Null)),\n        Err(payload) => http_contract_panic(payload),\n    }\n",
            );
        }
        (None, Some(err)) => {
            out.push_str(
                "    match outcome {\n        Ok(()) => crate::runtime_http::Response::json(200, crate::runtime_http::json_to_string(&crate::runtime_http::Json::Null)),\n        Ok(Err(err)) => {\n",
            );
            out.push_str(&gen_error_mapping(hir, route, &err));
            out.push_str(
                "            crate::runtime_http::Response::json(status, crate::runtime_http::error_body(code, \"rule 返回错误\", None))\n        }\n        Err(payload) => http_contract_panic(payload),\n    }\n",
            );
        }
    }
    out.push_str("}\n\n");
    out
}

/// 错误枚举 → (状态码, 错误码) 的匹配。
fn gen_error_mapping(hir: &HirProgram, route: &crate::hir::HirRoute, err: &str) -> String {
    let mut out = String::new();
    match hir.enums.iter().find(|e| e.name == err) {
        Some(e) => {
            out.push_str("            let (status, code) = match err {\n");
            for v in &e.variants {
                let status = route
                    .errors
                    .iter()
                    .find(|m| m.variant == *v)
                    .map(|m| m.status)
                    .unwrap_or(500);
                let _ = writeln!(
                    out,
                    "                {}::{} => ({} as u16, \"{}\"),",
                    err, v, status, v
                );
            }
            out.push_str("            };\n");
        }
        None => {
            out.push_str("            let _ = err;\n");
            out.push_str("            let (status, code): (u16, &str) = (500, \"Error\");\n");
        }
    }
    out
}

/// rule 返回类型 → (Ok 类型, 错误类型)。
fn result_types(return_type: &Option<String>) -> (Option<String>, Option<String>) {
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
    match inner.split_once(',') {
        Some((ok, err)) => (Some(ok.trim().to_string()), Some(err.trim().to_string())),
        None => (None, None),
    }
}

/// Heng 类型 → JSON 类别（按 **Rust 侧**类型判定，保证与 rule 签名一致）。
fn json_kind_of(hir: &HirProgram, ty: &str) -> JsonKind {
    let rust = rust_type_name(hir, ty);
    match rust.as_str() {
        "i64" | "u64" => JsonKind::Int,
        "f64" => JsonKind::Float,
        "String" => JsonKind::Text,
        "bool" => JsonKind::Bool,
        _ => {
            if let Some(inner) = rust
                .strip_prefix("Option<")
                .and_then(|s| s.strip_suffix('>'))
            {
                return JsonKind::Option(Box::new(json_kind_of_rust(hir, inner)));
            }
            json_kind_of_rust(hir, &rust)
        }
    }
}

/// Rust 类型名 → JSON 类别。
fn json_kind_of_rust(hir: &HirProgram, rust: &str) -> JsonKind {
    match rust {
        "i64" | "u64" => return JsonKind::Int,
        "f64" => return JsonKind::Float,
        "String" => return JsonKind::Text,
        "bool" => return JsonKind::Bool,
        _ => {}
    }
    if let Some(decl) = hir.types.iter().find(|x| x.name == rust) {
        return match &decl.kind {
            crate::hir::HirTypeKind::Alias { target } => json_kind_of(hir, target),
            crate::hir::HirTypeKind::Id { .. } => JsonKind::Id(rust.to_string()),
            crate::hir::HirTypeKind::Int { .. } | crate::hir::HirTypeKind::Decimal { .. } => {
                JsonKind::Int
            }
            crate::hir::HirTypeKind::TypeParam { .. } => JsonKind::Unsupported,
        };
    }
    if let Some(e) = hir.enums.iter().find(|e| e.name == rust) {
        return JsonKind::Enum(rust.to_string(), e.variants.clone());
    }
    if let Some(s) = hir.states.iter().find(|s| s.name == rust) {
        return JsonKind::Enum(rust.to_string(), s.variants.clone());
    }
    if let Some(sc) = hir
        .schemas
        .iter()
        .find(|s| schema_struct_name(&s.entity) == rust)
    {
        let fields = sc
            .fields
            .iter()
            .map(|f| (f.name.clone(), json_kind_of(hir, &f.ty)))
            .collect();
        return JsonKind::Row(fields);
    }
    JsonKind::Unsupported
}

/// 类型的取值域（别名解析后的 min/max）。
fn refinement_bounds(hir: &HirProgram, ty: &str) -> Option<(Option<i64>, Option<i64>)> {
    let mut name = ty.trim().to_string();
    for _ in 0..16 {
        let decl = hir.types.iter().find(|x| x.name == name)?;
        match &decl.kind {
            crate::hir::HirTypeKind::Alias { target } => name = target.clone(),
            crate::hir::HirTypeKind::Int { min, max } => return Some((*min, *max)),
            _ => return None,
        }
    }
    None
}

/// 取参来源的 JSON 表达式（`&Json`）。
fn gen_source_expr(_hir: &HirProgram, kind: &JsonKind, source: &BindSource, param: &str) -> String {
    match source {
        BindSource::Path(idx) => {
            let raw = format!("p{}", idx);
            gen_raw_source_expr(kind, &raw, param)
        }
        BindSource::Query => {
            let inner = gen_raw_source_expr(kind, "v", param);
            if matches!(kind, JsonKind::Option(_)) {
                // 可选参数：没传就是 None。
                return format!(
                    "match req.query_param(\"{}\") {{ Some(v) => {}, None => &crate::runtime_http::Json::Null }}",
                    param, inner
                );
            }
            format!(
                "match req.query_param(\"{}\") {{ Some(v) => {}, None => return http_bad_request(\"缺少查询参数 '{}'\") }}",
                param, inner, param
            )
        }
        BindSource::Body => {
            if matches!(kind, JsonKind::Option(_)) {
                // 可选参数：没这个字段就是 None。
                return format!(
                    "match body_obj.get(\"{}\") {{ Some(v) => v, None => &crate::runtime_http::Json::Null }}",
                    param
                );
            }
            format!(
                "match body_obj.get(\"{}\") {{ Some(v) => v, None => return http_bad_request(\"缺少参数 '{}'\") }}",
                param, param
            )
        }
    }
}

/// 生成绑定函数调用（类型专用的辅助函数）。
fn gen_bind_call(_hir: &HirProgram, kind: &JsonKind, src: &str, param: &str) -> String {
    match kind {
        JsonKind::Int => format!("__heng_bind_int({}, \"{}\")", src, param),
        JsonKind::Float => format!("__heng_bind_float({}, \"{}\")", src, param),
        JsonKind::Text => format!("__heng_bind_text({}, \"{}\")", src, param),
        JsonKind::Bool => format!("__heng_bind_bool({}, \"{}\")", src, param),
        JsonKind::Id(name) => format!("__heng_bind_id_{}({}, \"{}\")", name, src, param),
        JsonKind::Enum(name, _) => {
            format!("__heng_bind_enum_{}({}, \"{}\")", name, src, param)
        }
        JsonKind::Option(inner) => {
            let f = gen_bind_call(_hir, inner, src, param);
            let fname = match &**inner {
                JsonKind::Int => "__heng_bind_int".to_string(),
                JsonKind::Float => "__heng_bind_float".to_string(),
                JsonKind::Text => "__heng_bind_text".to_string(),
                JsonKind::Bool => "__heng_bind_bool".to_string(),
                JsonKind::Id(n) => format!("__heng_bind_id_{}", n),
                JsonKind::Enum(n, _) => format!("__heng_bind_enum_{}", n),
                _ => "__heng_bind_text".to_string(),
            };
            let _ = f;
            format!("__heng_bind_option({}, \"{}\", {})", src, param, fname)
        }
        _ => format!(
            "Err(\"参数 '{}' 的类型不能从 HTTP 绑定\".to_string())",
            param
        ),
    }
}

/// 原始字符串 → JSON 表达式。
fn gen_raw_source_expr(kind: &JsonKind, raw: &str, param: &str) -> String {
    match kind {
        JsonKind::Int => format!(
            "&match {}.parse::<i64>() {{ Ok(n) => crate::runtime_http::Json::Int(n), Err(_) => return http_bad_request(\"参数 '{}' 不是整数\") }}",
            raw, param
        ),
        JsonKind::Float => format!(
            "&match {}.parse::<f64>() {{ Ok(n) => crate::runtime_http::Json::Float(n), Err(_) => return http_bad_request(\"参数 '{}' 不是数字\") }}",
            raw, param
        ),
        JsonKind::Bool => format!(
            "&match {} {{ \"true\" => crate::runtime_http::Json::Bool(true), \"false\" => crate::runtime_http::Json::Bool(false), _ => return http_bad_request(\"参数 '{}' 不是布尔值\") }}",
            raw, param
        ),
        JsonKind::Text | JsonKind::Id(_) | JsonKind::Enum(_, _) => format!(
            "&crate::runtime_http::Json::Str({}.to_string())",
            raw
        ),
        JsonKind::Option(inner) => format!(
            "if {}.is_empty() {{ &crate::runtime_http::Json::Null }} else {{ {} }}",
            raw,
            gen_raw_source_expr(inner, raw, param)
        ),
        _ => format!(
            "&crate::runtime_http::Json::Null /* 参数 '{}' 类型不支持绑定 */",
            param
        ),
    }
}

/// Rust 值 → JSON 表达式。
fn gen_json_value_expr(hir: &HirProgram, kind: &JsonKind, value: &str) -> String {
    let _ = hir;
    match kind {
        JsonKind::Int => format!("crate::runtime_http::Json::Int({} as i64)", value),
        JsonKind::Float => format!("crate::runtime_http::Json::Float({} as f64)", value),
        JsonKind::Text => format!("crate::runtime_http::Json::Str({}.clone())", value),
        JsonKind::Bool => format!("crate::runtime_http::Json::Bool({})", value),
        JsonKind::Id(_) => format!(
            "crate::runtime_http::Json::Str({}.get().to_string())",
            value
        ),
        JsonKind::Enum(_, _) => format!(
            "crate::runtime_http::Json::Str(format!(\"{{:?}}\", {}))",
            value
        ),
        JsonKind::Option(inner) => format!(
            "match {} {{ Some(v) => {}, None => crate::runtime_http::Json::Null }}",
            value,
            gen_json_value_expr(hir, inner, "v")
        ),
        JsonKind::Row(fields) => {
            let mut items = String::new();
            for (name, fkind) in fields {
                let _ = write!(
                    items,
                    "(\"{}\".to_string(), {}), ",
                    name,
                    gen_json_value_expr(hir, fkind, &format!("{}.{}", value, name))
                );
            }
            format!("crate::runtime_http::Json::Obj(vec![{}])", items)
        }
        JsonKind::Unsupported => "crate::runtime_http::Json::Null".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::build_hir;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn gen(src: &str) -> String {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        generate_types(&build_hir(&ast))
    }

    fn gen_full(src: &str) -> String {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        let hir = build_hir(&ast);
        let mut out = generate_types(&hir);
        out.push_str(&generate_rules(&hir));
        out
    }

    #[test]
    fn generates_refinement_type_as_alias_with_bounds() {
        let code = gen("type Quantity = Int(min: 1, max: 9);");
        assert!(code.contains("pub type Quantity = i64;"), "{}", code);
        assert!(
            code.contains("pub const QUANTITY_MIN: i64 = 1;"),
            "{}",
            code
        );
        assert!(
            code.contains("pub const QUANTITY_MAX: i64 = 9;"),
            "{}",
            code
        );
    }

    #[test]
    fn generates_domain_id_as_newtype() {
        let code = gen("type SkuId = Id<Sku>;");
        assert!(code.contains("pub struct SkuId(pub u64);"), "{}", code);
        assert!(code.contains("impl SkuId"), "{}", code);
    }

    #[test]
    fn generates_state_as_enum() {
        let code = gen("state S { A; B; }");
        assert!(code.contains("pub enum S {"), "{}", code);
        assert!(code.contains("A,"), "{}", code);
        assert!(code.contains("B,"), "{}", code);
    }

    #[test]
    fn generates_schema_as_struct_with_row_suffix() {
        let code = gen("type SkuId = Id<Sku>; schema { Sku { id: SkuId; } }");
        assert!(code.contains("pub struct SkuRow {"), "{}", code);
        assert!(code.contains("pub id: SkuId,"), "{}", code);
    }

    #[test]
    fn generates_user_enum() {
        let code = gen("enum ReserveError { Conflict; OutboxFailed; }");
        assert!(code.contains("pub enum ReserveError {"), "{}", code);
        assert!(code.contains("Conflict,"), "{}", code);
    }

    #[test]
    fn unknown_type_falls_back_without_panicking() {
        let code = gen("schema { Sku { id: Mystery; } }");
        assert!(code.contains("pub struct SkuRow {"), "{}", code);
        assert!(code.contains("pub id: i64,"), "{}", code);
    }

    #[test]
    fn schema_and_id_type_do_not_collide() {
        let code = gen("type SkuId = Id<Sku>; schema { Sku { id: SkuId; } }");
        assert!(code.contains("pub struct SkuRow {"), "{}", code);
        assert!(code.contains("pub struct SkuId(pub u64);"), "{}", code);
    }

    #[test]
    fn state_and_enum_names_are_valid_field_types() {
        let code = gen("state ReservationStatus { Pending; } enum Kind { A; }
             schema { Res { status: ReservationStatus; kind: Kind; } }");
        assert!(code.contains("pub status: ReservationStatus,"), "{}", code);
        assert!(code.contains("pub kind: Kind,"), "{}", code);
    }

    #[test]
    fn gen_expr_renders_paths_with_double_colon() {
        let hir = build_hir(&Parser::new(Lexer::new("").tokenize()).parse_program());
        let ctx = CodegenCtx {
            hir: &hir,
            rule_name: "R".to_string(),
            param_types: std::collections::HashMap::new(),
            error_type: String::new(),
            option_bindings: std::collections::HashSet::new(),
            function_names: std::collections::HashSet::new(),
            exit_label: None,
            in_transaction: false,
        };
        let e = Expr::Path {
            segments: vec!["ReservationStatus".into(), "Reserved".into()],
        };
        assert_eq!(gen_expr(&ctx, &e), "ReservationStatus::Reserved");
    }

    #[test]
    fn gen_expr_renders_binary_and_call() {
        let hir = build_hir(&Parser::new(Lexer::new("").tokenize()).parse_program());
        let ctx = CodegenCtx {
            hir: &hir,
            rule_name: "R".to_string(),
            param_types: std::collections::HashMap::new(),
            error_type: String::new(),
            option_bindings: std::collections::HashSet::new(),
            function_names: std::collections::HashSet::new(),
            exit_label: None,
            in_transaction: false,
        };
        let e = Expr::Binary {
            op: crate::expr::BinOp::Ge,
            lhs: Box::new(Expr::Ident("qty".into())),
            rhs: Box::new(Expr::IntLiteral(1)),
        };
        assert_eq!(gen_expr(&ctx, &e), "qty >= 1");
    }

    #[test]
    fn gen_stmt_renders_let_with_type() {
        let hir =
            build_hir(&Parser::new(Lexer::new("type StockQty = Int;").tokenize()).parse_program());
        let ctx = CodegenCtx {
            hir: &hir,
            rule_name: "R".to_string(),
            param_types: std::collections::HashMap::new(),
            error_type: String::new(),
            option_bindings: std::collections::HashSet::new(),
            function_names: std::collections::HashSet::new(),
            exit_label: None,
            in_transaction: false,
        };
        let s = Stmt::Let {
            name: "next_qty".into(),
            ty: Some("StockQty".into()),
            init: Expr::IntLiteral(0),
            line: 1,
        };
        let out = gen_stmt(&ctx, &s, 1);
        assert!(out.contains("let mut next_qty: StockQty = 0;"), "{}", out);
    }

    fn ctx_of(hir: &crate::hir::HirProgram) -> CodegenCtx<'_> {
        CodegenCtx {
            hir,
            rule_name: "R".to_string(),
            param_types: std::collections::HashMap::new(),
            error_type: String::new(),
            option_bindings: std::collections::HashSet::new(),
            function_names: std::collections::HashSet::new(),
            exit_label: None,
            in_transaction: false,
        }
    }

    #[test]
    fn gen_stmt_renders_while_and_assign() {
        let hir =
            build_hir(&Parser::new(Lexer::new("type Int_ = Int;").tokenize()).parse_program());
        let ctx = ctx_of(&hir);
        let s = Stmt::While {
            cond: Expr::Binary {
                op: crate::expr::BinOp::Lt,
                lhs: Box::new(Expr::Ident("i".into())),
                rhs: Box::new(Expr::Ident("n".into())),
            },
            body: vec![Stmt::Assign {
                name: "i".into(),
                value: Expr::Binary {
                    op: crate::expr::BinOp::Add,
                    lhs: Box::new(Expr::Ident("i".into())),
                    rhs: Box::new(Expr::IntLiteral(1)),
                },
                line: 1,
            }],
            line: 1,
        };
        let out = gen_stmt(&ctx, &s, 1);
        assert!(out.contains("while i < n {"), "{}", out);
        assert!(out.contains("i = i + 1;"), "{}", out);
    }

    #[test]
    fn gen_stmt_renders_for_range() {
        let hir = build_hir(&Parser::new(Lexer::new("type Q = Int;").tokenize()).parse_program());
        let ctx = ctx_of(&hir);
        let s = Stmt::For {
            var: "i".into(),
            iter: Expr::Range {
                start: Box::new(Expr::IntLiteral(0)),
                end: Box::new(Expr::IntLiteral(3)),
            },
            body: vec![Stmt::Assign {
                name: "acc".into(),
                value: Expr::Binary {
                    op: crate::expr::BinOp::Add,
                    lhs: Box::new(Expr::Ident("acc".into())),
                    rhs: Box::new(Expr::Ident("i".into())),
                },
                line: 2,
            }],
            line: 2,
        };
        let out = gen_stmt(&ctx, &s, 1);
        assert!(out.contains("for i in 0..3 {"), "{}", out);
    }

    #[test]
    fn replaces_result_only_as_whole_identifier() {
        assert_eq!(
            replace_ident("result >= 0", "result", "__result"),
            "__result >= 0"
        );
        assert_eq!(
            replace_ident("result_ok > 0", "result", "__result"),
            "result_ok > 0"
        );
        assert_eq!(
            replace_ident("my_result + result", "result", "__result"),
            "my_result + __result"
        );
    }

    #[test]
    fn gen_stmt_renders_break_and_continue() {
        let hir = build_hir(&Parser::new(Lexer::new("type Q = Int;").tokenize()).parse_program());
        let ctx = ctx_of(&hir);
        assert!(gen_stmt(&ctx, &Stmt::Break { line: 1 }, 1).contains("break;"));
        assert!(gen_stmt(&ctx, &Stmt::Continue { line: 1 }, 1).contains("continue;"));
    }

    #[test]
    fn generates_rule_with_requires_assertion() {
        let code = gen_full(
            "type Qty = Int;
             rule R(qty: Qty) {
               contract { requires(qty >= 1); }
               impl @ai { return Ok(qty); }
             }",
        );
        assert!(code.contains("pub fn r("), "{}", code);
        assert!(code.contains("requires violated"), "{}", code);
    }

    #[test]
    fn generates_check_assertion() {
        let code = gen_full(
            "type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } }
             rule R(sku_id: SkuId) {
               context { sku_before = db.Sku.get(sku_id); }
               contract { checks { sku_before.is_some(); } }
               impl @ai { return Ok(sku_before.is_some()); }
             }",
        );
        assert!(code.contains("check violated"), "{}", code);
    }

    #[test]
    fn generates_effects_ctx_with_only_declared_tables() {
        let code = gen_full(
            "type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } Account { id: Int; } }
             rule R(sku_id: SkuId) {
               effects { read(db.Sku, by: sku_id); }
               impl @ai { return Ok(true); }
             }",
        );
        assert!(code.contains("fn sku(&mut self)"), "{}", code);
        assert!(!code.contains("fn account(&mut self)"), "{}", code);
    }

    #[test]
    fn requires_context_includes_param_values() {
        let code = gen_full(
            "type Qty = Int;
             rule R(qty: Qty) {
               contract { requires(qty >= 1); }
               impl @ai { return Ok(qty); }
             }",
        );
        assert!(code.contains("params={:?}"), "{}", code);
        assert!(code.contains("&qty"), "{}", code);
    }

    #[test]
    fn schema_entity_as_field_type_maps_to_row_struct() {
        let code = gen("schema { Sku { id: Int; } Order { sku: Sku; } }");
        assert!(code.contains("pub sku: SkuRow,"), "{}", code);
    }
}
