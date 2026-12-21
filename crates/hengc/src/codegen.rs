//! Rust 代码生成。
//!
//! M2-2a-1 只生成**类型层**：`type` / `state` / `schema` / `enum`。
//! rule 函数体在 M2-2a-2 生成。

use std::fmt::Write;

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
    fn schema_entity_as_field_type_maps_to_row_struct() {
        let code = gen("schema { Sku { id: Int; } Order { sku: Sku; } }");
        assert!(code.contains("pub sku: SkuRow,"), "{}", code);
    }
}
