use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn parses_function_with_contract_and_impl() {
    let h = hir(r#"
        type Qty = Int(min: 1);
        function ApplyDiscount(qty: Qty, price: Int): Result<Int, DiscountError> {
          intent { "按数量打折。" }
          contract { requires(qty >= 1); }
          impl { let total = price * qty; return Ok(total); }
        }
    "#);
    assert_eq!(h.functions.len(), 1);
    let f = &h.functions[0];
    assert_eq!(f.name, "ApplyDiscount");
    assert_eq!(f.params.len(), 2);
    assert_eq!(f.params[0].ty, "Qty");
    assert_eq!(f.return_type.as_deref(), Some("Result<Int, DiscountError>"));
    assert_eq!(f.intent.as_deref(), Some("按数量打折。"));
    assert_eq!(f.contract.requires.len(), 1);
    assert!(!f.body.is_empty());
}

#[test]
fn flags_effect_blocks_in_function() {
    let h = hir(r#"
        function F() {
          context { x_before: Option<S> = db.S.get(id); }
          effects { read(db.S, by: id); }
          idempotency { key: (id); }
          impl { return Ok(1); }
        }
    "#);
    let f = &h.functions[0];
    assert!(f.has_context);
    assert!(f.has_effects);
    assert!(f.has_idempotency);
}

#[test]
fn rule_and_function_coexist() {
    let h = hir(r#"
        function A(): Int { impl { return 1; } }
        rule R(): Result<Int, E> { impl { return Ok(A()); } }
    "#);
    assert_eq!(h.functions.len(), 1);
    assert_eq!(h.rules.len(), 1);
    assert_eq!(h.rules[0].name, "R");
}
