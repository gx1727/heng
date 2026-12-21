use std::path::Path;

use hengc::expr::{Expr, MatchBody, Stmt};
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn parse_file(name: &str) -> hengc::ast::ProgramAst {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    let src = std::fs::read_to_string(&p).unwrap();
    Parser::new(Lexer::new(&src).tokenize()).parse_program()
}

#[test]
fn reserve_stock_impl_has_expected_statement_shape() {
    let ast = parse_file("valid_reserve_stock.heng");
    assert_eq!(ast.rules.len(), 1);
    let body = &ast.rules[0].impl_body;
    // let sku = match (...) { ... };
    // let next_qty: StockQty = ... or { ... };
    // transaction { ... } on_abort(err) { ... }
    // return Ok(...);
    assert_eq!(body.len(), 4, "得到 {:#?}", body);
    match &body[0] {
        Stmt::Let { name, init, .. } => {
            assert_eq!(name, "sku");
            assert!(matches!(init, Expr::Match { .. }));
        }
        other => panic!("期望 Let, 得到 {:?}", other),
    }
    match &body[1] {
        Stmt::Let { name, ty, init, .. } => {
            assert_eq!(name, "next_qty");
            assert_eq!(ty.as_deref(), Some("StockQty"));
            assert!(matches!(init, Expr::Or { .. }));
        }
        other => panic!("期望 Let, 得到 {:?}", other),
    }
    assert!(matches!(&body[2], Stmt::Transaction { .. }));
    assert!(matches!(&body[3], Stmt::Return { .. }));
}

#[test]
fn reserve_stock_contract_is_fully_parsed() {
    let ast = parse_file("valid_reserve_stock.heng");
    let c = ast.rules[0].contract.as_ref().unwrap();
    assert_eq!(c.requires.len(), 1);
    assert_eq!(c.requires[0].text, "qty >= 1");
    assert!(c.requires[0].comparison.is_some());
    assert_eq!(c.checks.len(), 1);
    assert_eq!(c.ensures.len(), 2);
    assert_eq!(c.after_refs.len(), 1);
}

#[test]
fn match_arm_with_return_is_parsed_as_statement_body() {
    let ast = parse_file("valid_reserve_stock.heng");
    let body = &ast.rules[0].impl_body;
    let init = match &body[0] {
        Stmt::Let { init, .. } => init,
        other => panic!("期望 Let, 得到 {:?}", other),
    };
    let arms = match init {
        Expr::Match { arms, .. } => arms,
        other => panic!("期望 Match, 得到 {:?}", other),
    };
    assert_eq!(arms.len(), 2);
    // `None => return Err(...)` 的分支体是语句（return 属于 rule，不属于 match）
    assert!(matches!(
        &arms[1].body,
        MatchBody::Stmt(Stmt::Return { .. })
    ));
}
