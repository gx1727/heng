use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;
use hengc::spectest::{contract_marks, generate_spec_tests};

fn parse(src: &str) -> hengc::ast::ProgramAst {
    Parser::new(Lexer::new(src).tokenize()).parse_program()
}

#[test]
fn generated_tests_carry_contract_marks() {
    let src = "type Qty = Int;
                rule R(qty: Qty) {
                  contract { requires(qty >= 1); }
                  impl @ai { }
                }";
    let hir = build_hir(&parse(src));
    let code = generate_spec_tests(&hir);
    assert!(
        code.contains("// hengc-contract: requires qty >= 1"),
        "{}",
        code
    );
}

#[test]
fn marks_are_listed_for_coverage() {
    let src = "type Qty = Int;
                rule R(qty: Qty) {
                  contract { requires(qty >= 1); }
                  impl @ai { }
                }";
    let hir = build_hir(&parse(src));
    let marks = contract_marks(&hir);
    assert!(
        marks.iter().any(|m| m == "requires qty >= 1"),
        "{:?}",
        marks
    );
}

#[test]
fn transition_marks_are_listed() {
    let src = "state S { A; B; transitions { A -> B; } }
                rule R() { impl @ai { transition(cur, S.B, expected_version: v); } }";
    let hir = build_hir(&parse(src));
    let marks = contract_marks(&hir);
    assert!(
        marks
            .iter()
            .any(|m| m.contains("transition") && m.contains("S")),
        "{:?}",
        marks
    );
}
