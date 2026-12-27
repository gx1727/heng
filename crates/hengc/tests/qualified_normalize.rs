use std::collections::HashSet;

use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::normalize::{strip_expr_qualifier, strip_type_qualifiers};
use hengc::parser::Parser;

fn qs(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn strips_type_qualifiers_recursively() {
    let q = qs(&["m"]);
    assert_eq!(strip_type_qualifiers("m.Qty", &q), "Qty");
    assert_eq!(strip_type_qualifiers("Option<m.Qty>", &q), "Option<Qty>");
    assert_eq!(strip_type_qualifiers("Id<m.Sku>", &q), "Id<Sku>");
    assert_eq!(
        strip_type_qualifiers("Result<m.Money, m.Err>", &q),
        "Result<Money, Err>"
    );
    assert_eq!(strip_type_qualifiers("Other.Qty", &q), "Other.Qty");
    assert_eq!(strip_type_qualifiers("Qty", &q), "Qty");
}

#[test]
fn strips_qualified_path_in_expr() {
    let q = qs(&["m"]);
    let tokens = Lexer::new("m.OrderStatus.Placed").tokenize();
    let mut p = Parser::new(tokens);
    let mut e = p.parse_expr().unwrap();
    strip_expr_qualifier(&mut e, &q);
    let ctx_hir = hir("");
    let ctx = hengc::codegen::CodegenCtx {
        hir: &ctx_hir,
        rule_name: "R".to_string(),
        param_types: std::collections::HashMap::new(),
        error_type: String::new(),
        option_bindings: std::collections::HashSet::new(),
        function_names: std::collections::HashSet::new(),
        exit_label: None,
        in_transaction: false,
    };
    assert_eq!(hengc::codegen::gen_expr(&ctx, &e), "OrderStatus::Placed");
}

#[test]
fn strips_qualified_call_in_expr() {
    let q = qs(&["m"]);
    let tokens = Lexer::new("m.Doubled(3)").tokenize();
    let mut p = Parser::new(tokens);
    let mut e = p.parse_expr().unwrap();
    strip_expr_qualifier(&mut e, &q);
    let ctx_hir = hir("");
    let names: HashSet<String> = ["Doubled"].iter().map(|s| s.to_string()).collect();
    let ctx = hengc::codegen::CodegenCtx {
        hir: &ctx_hir,
        rule_name: "R".to_string(),
        param_types: std::collections::HashMap::new(),
        error_type: String::new(),
        option_bindings: std::collections::HashSet::new(),
        function_names: names,
        exit_label: None,
        in_transaction: false,
    };
    assert_eq!(hengc::codegen::gen_expr(&ctx, &e), "doubled(3)");
}

#[test]
fn hir_is_normalized_but_ast_keeps_qualifiers() {
    let src = r#"
        import models as m;
        pub function Price(q: m.Qty): Result<m.Money, m.Err> {
          impl { let x = m.Doubled(q); return Ok(x); }
        }
        pub rule R(q: m.Qty): Result<m.Money, m.Err> { impl { return Ok(q); } }
    "#;
    let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
    assert_eq!(ast.functions[0].params[0].ty, "m.Qty"); // AST 保留限定
    let h = build_hir(&ast);
    assert_eq!(h.functions[0].params[0].ty, "Qty"); // HIR 是裸名
    assert_eq!(
        h.functions[0].return_type.as_deref(),
        Some("Result<Money, Err>")
    );
    let h2 = build_hir(
        &Parser::new(
            Lexer::new(
                "import models as m;\nschema { Sku { id: m.SkuId; } }\ntype SkuId = Id<m.Sku>;",
            )
            .tokenize(),
        )
        .parse_program(),
    );
    assert_eq!(h2.schemas[0].fields[0].ty, "SkuId");
}

#[test]
fn facts_are_normalized() {
    let ast = Parser::new(
        Lexer::new(
            "import models as m;\ntype SkuId = Id<m.Sku>;\nrule R(q: m.Qty) { impl @ai {} }",
        )
        .tokenize(),
    )
    .parse_program();
    let facts = hengc::facts::facts_of(&ast);
    assert_eq!(facts.rules[0].params[0].ty, "Qty");
    assert!(matches!(
        &facts.types[0].kind,
        hengc::facts::TypeFactKind::Id { entity } if entity == "Sku"
    ));
}
