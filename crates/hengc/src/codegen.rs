//! Rust 代码生成。
//!
//! M2-2a-1 只生成**类型层**：`type` / `state` / `schema` / `enum`。
//! rule 函数体在 M2-2a-2 生成。

use std::fmt::Write;

use crate::ast::{Comparison, Operand};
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
        "Option" | "Result" | "List" | "Map" => name.to_string(),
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
    out.push_str("// 由 hengc 自动生成，请勿手工修改。\n");
    out.push_str("#![allow(dead_code, unused_variables, unused_mut)]\n\n");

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
pub struct CodegenCtx<'a> {
    pub hir: &'a HirProgram,
    pub rule_name: String,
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
    matches!(expr, Expr::MethodCall { receiver, .. }
        if matches!(&**receiver, Expr::Field { base, .. } if matches!(&**base, Expr::Ident(r) if r == "db")))
}

/// 生成 Rust 表达式文本。
pub fn gen_expr(ctx: &CodegenCtx, expr: &Expr) -> String {
    match expr {
        Expr::IntLiteral(n) => n.to_string(),
        Expr::StringLiteral(s) => format!("{:?}", s),
        Expr::BoolLiteral(b) => b.to_string(),
        Expr::Ident(s) => s.clone(),
        Expr::Path { segments } => rust_path(segments),
        Expr::Field { base, name } => format!("{}.{}", gen_expr(ctx, base), name),
        Expr::Call { callee, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => gen_expr(ctx, e),
                    Arg::Named { name, value } => {
                        format!("{}: {}", name, gen_expr(ctx, value))
                    }
                })
                .collect();
            format!("{}({})", gen_expr(ctx, callee), a.join(", "))
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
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
                let body = match &arm.body {
                    MatchBody::Expr(e) => gen_expr(ctx, e),
                    MatchBody::Stmt(s) => gen_stmt(ctx, s, 2).trim_end().to_string(),
                };
                out.push_str(&format!(
                    "\n        {} => {},",
                    gen_pattern(&arm.pattern),
                    body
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
            if is_result {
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
                "{}let {}: {} = {};\n",
                pad,
                name,
                rust_type_name(ctx.hir, t),
                gen_expr(ctx, init)
            ),
            None => format!("{}let {} = {};\n", pad, name, gen_expr(ctx, init)),
        },
        Stmt::Expr { expr, .. } => format!("{}{};\n", pad, gen_expr(ctx, expr)),
        Stmt::Return { value, .. } => match value {
            Some(v) => format!("{}return {};\n", pad, gen_expr(ctx, v)),
            None => format!("{}return;\n", pad),
        },
        Stmt::Raise { error, .. } => {
            format!("{}return Err({});\n", pad, gen_expr(ctx, error))
        }
        Stmt::Transaction { body, on_abort, .. } => {
            gen_transaction(ctx, body, on_abort.as_ref(), indent)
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
    indent: usize,
) -> String {
    let pad = "    ".repeat(indent);
    let mut out = String::new();
    out.push_str(&format!("{}let tx_result: Result<(), ()> = (|| {{\n", pad));
    out.push_str(&gen_block(ctx, body, indent + 2));
    out.push_str(&format!("{}    Ok(())\n", pad));
    out.push_str("})();\n");
    out.push_str(&format!("{}match tx_result {{\n", pad));
    out.push_str(&format!("{}    Ok(()) => {{ ctx.commit(); }}\n", pad));
    out.push_str(&format!("{}    Err(e) => {{\n", pad));
    out.push_str(&format!("{}        ctx.rollback();\n", pad));
    if let Some(b) = on_abort {
        out.push_str(&gen_block(ctx, &b.stmts, indent + 2));
    }
    out.push_str(&format!("{}        return Err(e.into());\n", pad));
    out.push_str(&format!("{}    }}\n", pad));
    out.push_str(&format!("{}}}\n", pad));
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

/// 生成 App 结构体、Entity 实现与 rule 函数。
pub fn generate_rules(hir: &HirProgram) -> String {
    let mut out = String::new();

    // ---- App：持有各实体的表 ----
    out.push_str("pub struct App {\n");
    for s in &hir.schemas {
        let _ = writeln!(
            out,
            "    pub {}: runtime::Table<{}>,",
            snake(&s.entity),
            schema_struct_name(&s.entity)
        );
    }
    out.push_str("    pub outbox: Vec<runtime::OutboxEvent>,\n");
    out.push_str("}\n\n");

    out.push_str("impl Default for App {\n    fn default() -> Self {\n        App {\n");
    for s in &hir.schemas {
        let _ = writeln!(
            out,
            "            {}: runtime::Table::new(),",
            snake(&s.entity)
        );
    }
    out.push_str("            outbox: Vec::new(),\n        }\n    }\n}\n\n");

    // ---- Entity 实现 ----
    for s in &hir.schemas {
        let row = schema_struct_name(&s.entity);
        let _ = writeln!(out, "impl runtime::Entity for {} {{", row);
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
    let ctx_name = format!("{}Ctx", capitalize(&fn_name));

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

    let _ = writeln!(out, "pub struct {}<'a> {{", ctx_name);
    for t in &tables {
        let _ = writeln!(
            out,
            "    {}: &'a mut runtime::Table<{}>,",
            snake(t),
            schema_struct_name(t)
        );
    }
    if emits {
        out.push_str("    outbox: &'a mut Vec<runtime::OutboxEvent>,\n");
    }
    out.push_str("}\n\n");

    let _ = writeln!(out, "impl<'a> {}<'a> {{", ctx_name);
    let _ = writeln!(out, "    pub fn new(app: &'a mut App) -> Self {{");
    let _ = writeln!(out, "        {} {{", ctx_name);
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
            "    pub fn {}(&mut self) -> &mut runtime::Table<{}> {{ self.{} }}",
            snake(t),
            schema_struct_name(t),
            snake(t)
        );
    }
    if emits {
        out.push_str(
            "    pub fn outbox(&mut self) -> &mut Vec<runtime::OutboxEvent> { self.outbox }\n",
        );
    }
    // 提交 / 回滚：覆盖 ctx 能触及的全部表。
    out.push_str("    pub fn commit(&mut self) {\n");
    for t in &tables {
        let _ = writeln!(out, "        self.{}.commit();", snake(t));
    }
    out.push_str("    }\n");
    out.push_str("    pub fn rollback(&mut self) {\n");
    for t in &tables {
        let _ = writeln!(out, "        self.{}.rollback();", snake(t));
    }
    out.push_str("    }\n");
    out.push_str("}\n\n");

    // ---- 函数签名 ----
    let ret = match &r.return_type {
        Some(t) => rust_type_name(hir, t),
        None => "()".to_string(),
    };
    let _ = writeln!(out, "pub fn {}(", fn_name);
    let _ = writeln!(out, "    ctx: &mut {}<'a>,", ctx_name);
    for p in &r.params {
        let _ = writeln!(out, "    {}: {},", p.name, rust_type_name(hir, &p.ty));
    }
    let _ = writeln!(out, ") -> {} {{", ret);

    let ctx = CodegenCtx {
        hir,
        rule_name: r.name.clone(),
    };

    // ---- requires 断言（仅 Runtime 类需要运行时断言）----
    let intervals = crate::analysis::hir_param_intervals(hir, &r.params);
    for req in &r.contract.requires {
        let cmp = match &req.comparison {
            Some(c) => c,
            None => {
                out.push_str(&format!(
                    "    runtime::assert_or_panic(false, \"requires violated: {}\");\n",
                    req.text
                ));
                continue;
            }
        };
        let verdict = crate::analysis::classify(cmp, &intervals);
        if verdict == crate::analysis::Verdict::Runtime {
            out.push_str(&format!(
                "    runtime::assert_or_panic({}, \"requires violated: {}\");\n",
                gen_expr(&ctx, &comparison_to_expr(cmp)),
                req.text
            ));
        }
    }

    // ---- context 读取 ----
    for c in &r.context {
        if let Some(entity) = &c.entity {
            let key_field = hir
                .schemas
                .iter()
                .find(|s| &s.entity == entity)
                .and_then(|s| s.fields.iter().find(|f| f.name == "id"))
                .map(|f| f.name.clone());
            let _ = writeln!(
                out,
                "    let {}: Option<{}> = ctx.{}.get({});",
                c.name,
                schema_struct_name(entity),
                snake(entity),
                key_field
                    .map(|f| format!("{}.get() as i64", f))
                    .unwrap_or_else(|| "0".to_string())
            );
        }
    }

    // ---- checks 断言 ----
    for check in &r.contract.checks {
        out.push_str(&format!(
            "    runtime::assert_or_panic({}, \"check violated: {}\");\n",
            gen_expr(&ctx, &parse_expr_text(check)),
            check
        ));
    }

    // ---- impl 体 ----
    out.push_str(&gen_block(&ctx, &r.body, 1));

    // ---- ensures 断言 ----
    for ens in &r.contract.ensures {
        if let Some(text) = rewrite_ensures(hir, r, &ens.text) {
            out.push_str(&format!(
                "    runtime::assert_or_panic({}, \"ensures violated: {}\");\n",
                text, ens.text
            ));
        }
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
    };
    Some(gen_expr(&ctx, &expr))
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
        };
        let s = Stmt::Let {
            name: "next_qty".into(),
            ty: Some("StockQty".into()),
            init: Expr::IntLiteral(0),
            line: 1,
        };
        let out = gen_stmt(&ctx, &s, 1);
        assert!(out.contains("let next_qty: StockQty = 0;"), "{}", out);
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
    fn schema_entity_as_field_type_maps_to_row_struct() {
        let code = gen("schema { Sku { id: Int; } Order { sku: Sku; } }");
        assert!(code.contains("pub sku: SkuRow,"), "{}", code);
    }
}
