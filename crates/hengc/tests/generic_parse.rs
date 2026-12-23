use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn parses_single_type_param_with_constraint() {
    let h = hir("function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }");
    assert_eq!(h.functions.len(), 1);
    let tp = &h.functions[0].type_params;
    assert_eq!(tp.len(), 1);
    assert_eq!(tp[0].name, "T");
    assert_eq!(tp[0].constraint.as_deref(), Some("Numeric"));
    assert_eq!(h.functions[0].params.len(), 2);
}

#[test]
fn parses_multiple_type_params_mixed_constraints() {
    let h = hir("function P<A: Comparable, B>(a: A, b: B): B { impl { return b; } }");
    let tp = &h.functions[0].type_params;
    assert_eq!(tp.len(), 2);
    assert_eq!(tp[0].name, "A");
    assert_eq!(tp[0].constraint.as_deref(), Some("Comparable"));
    assert_eq!(tp[1].name, "B");
    assert_eq!(tp[1].constraint, None);
}

#[test]
fn plain_function_has_no_type_params() {
    let h = hir("function F(x: Int): Int { impl { return x; } }");
    assert!(h.functions[0].type_params.is_empty());
}

#[test]
fn rule_name_followed_by_lt_does_not_hang_or_panic() {
    let h = hir("type Q = Int;\nrule R<T>(a: T) { impl @ai {} }\n");
    assert_eq!(h.types.len(), 1);
    assert!(h.rules.is_empty());
}

#[test]
fn type_params_are_registered_as_type_param_kind() {
    let h = hir("function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }");
    assert!(h
        .types
        .iter()
        .any(|t| t.name == "T" && matches!(t.kind, hengc::hir::HirTypeKind::TypeParam { .. })));
}
