//! Rust 代码生成。
//!
//! M2-2a-1 只生成**类型层**：`type` / `state` / `schema` / `enum`。
//! rule 函数体在 M2-2a-2 生成。

use std::fmt::Write;

use crate::expr::{Arg, BinOp, Expr, MatchBody, OrHandler, Pattern, Stmt, UnOp};
use crate::hir::{HirProgram, HirTypeKind};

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
    fn schema_entity_as_field_type_maps_to_row_struct() {
        let code = gen("schema { Sku { id: Int; } Order { sku: Sku; } }");
        assert!(code.contains("pub sku: SkuRow,"), "{}", code);
    }
}
