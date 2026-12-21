//! 契约骨架模板生成：让「契约先行」有实际载体。
//!
//! 生成的模板引用项目里**真实存在**的类型与实体，且必须能被自己的检查器接受
//! （零诊断）——否则模板本身就是错的。

use crate::hir::HirProgram;

/// 生成一条 rule 的 `.heng` 模板。
pub fn generate_rule_template(hir: &HirProgram, rule_name: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "// 由 hengc new rule 生成 —— 契约先行，实现完成后请删掉本行。\nrule {}(\n",
        rule_name
    ));

    // 参数：从项目里挑不出合适的，先留空由人填。
    out.push_str("  // TODO: 列出这条 rule 的输入参数\n");
    out.push_str("): Result<(), RuleError> {\n");
    out.push_str("  intent {\n");
    out.push_str(&format!(
        "    \"TODO: 用一句话说明 {} 的业务目的（人读）\"\n",
        rule_name
    ));
    out.push_str("  }\n\n");

    out.push_str("  idempotency {\n");
    out.push_str("    key: ();\n");
    out.push_str("    replay: return_previous_result;\n");
    out.push_str("  }\n\n");

    out.push_str("  context {\n");
    out.push_str("    // TODO: 读取上下文快照（只读，不得有副作用）\n");
    out.push_str("  }\n\n");

    out.push_str("  contract {\n");
    out.push_str("    requires();\n");
    out.push_str("    checks {\n");
    out.push_str("      // TODO: 业务前置条件\n");
    out.push_str("    }\n");
    out.push_str("    ensures(result.is_ok() implies true);\n");
    out.push_str("  }\n\n");

    out.push_str("  effects {\n");
    out.push_str("    // TODO: 声明允许的读/写/事件（越界会被编译期拦截）\n");
    out.push_str("  }\n\n");

    out.push_str("  impl @ai {\n");
    out.push_str("    // TODO: 实现（可由 AI 生成，契约由编译器保证）\n");
    out.push_str("  }\n");
    out.push_str("}\n");

    // 附上项目里可用的类型与实体清单，方便填模板。
    if !hir.types.is_empty() || !hir.schemas.is_empty() {
        out.push_str("\n// 项目中可用的类型与实体：\n");
        for t in &hir.types {
            out.push_str(&format!("//   type {}\n", t.name));
        }
        for s in &hir.schemas {
            let fields: Vec<String> = s
                .fields
                .iter()
                .map(|f| format!("{}: {}", f.name, f.ty))
                .collect();
            out.push_str(&format!(
                "//   schema {} {{ {} }}\n",
                s.entity,
                fields.join(", ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn hir(src: &str) -> HirProgram {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        crate::hir::build_hir(&ast)
    }

    #[test]
    fn template_contains_all_contract_sections() {
        let t = generate_rule_template(&hir(""), "ReserveStock");
        for section in [
            "rule ReserveStock(",
            "intent {",
            "idempotency {",
            "context {",
            "contract {",
            "effects {",
            "impl @ai {",
        ] {
            assert!(t.contains(section), "缺少 {}:\n{}", section, t);
        }
    }

    #[test]
    fn template_lists_project_types() {
        let h = hir("type SkuId = Id<Sku>; schema { Sku { id: SkuId; } }");
        let t = generate_rule_template(&h, "R");
        assert!(t.contains("type SkuId"), "{}", t);
        assert!(t.contains("schema Sku"), "{}", t);
    }
}
