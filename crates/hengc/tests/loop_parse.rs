use hengc::expr::{Expr, Stmt};
use hengc::lexer::{Lexer, TokenKind};
use hengc::parser::Parser;

fn stmts(src: &str) -> Vec<Stmt> {
    let tokens = Lexer::new(src).tokenize();
    let mut p = Parser::new(tokens.clone());
    p.parse_stmt_list(tokens)
}

#[test]
fn range_does_not_get_swallowed_by_number_literal() {
    let toks = Lexer::new("0..3").tokenize();
    let kinds: Vec<&TokenKind> = toks.iter().map(|t| &t.kind).collect();
    assert!(
        matches!(kinds[0], TokenKind::NumberLit(s) if s == "0"),
        "{:?}",
        kinds
    );
    assert!(matches!(kinds[1], TokenKind::DotDot), "{:?}", kinds);
    assert!(
        matches!(kinds[2], TokenKind::NumberLit(s) if s == "3"),
        "{:?}",
        kinds
    );
}

#[test]
fn float_literal_still_works() {
    let toks = Lexer::new("1.5").tokenize();
    assert!(matches!(&toks[0].kind, TokenKind::NumberLit(s) if s == "1.5"));
}

#[test]
fn parses_while_with_cond_and_body() {
    let s = stmts("while (i < n) { i = i + 1; }");
    match &s[0] {
        Stmt::While { cond, body, .. } => {
            assert!(matches!(cond, Expr::Binary { .. }));
            assert_eq!(body.len(), 1);
        }
        other => panic!("期望 While，得到 {:?}", other),
    }
}

#[test]
fn parses_for_range() {
    let s = stmts("for i in 0..3 { acc = acc + i; }");
    match &s[0] {
        Stmt::For {
            var, iter, body, ..
        } => {
            assert_eq!(var, "i");
            assert!(matches!(iter, Expr::Range { .. }));
            assert_eq!(body.len(), 1);
        }
        other => panic!("期望 For，得到 {:?}", other),
    }
}

#[test]
fn parses_break_continue_assign() {
    let s = stmts("while (x) { break; continue; x = 1; }");
    match &s[0] {
        Stmt::While { body, .. } => {
            assert!(matches!(body[0], Stmt::Break { .. }));
            assert!(matches!(body[1], Stmt::Continue { .. }));
            assert!(matches!(&body[2], Stmt::Assign { name, .. } if name == "x"));
        }
        other => panic!("期望 While，得到 {:?}", other),
    }
}

#[test]
fn equality_is_not_assignment() {
    let s = stmts("x == y;");
    assert!(matches!(&s[0], Stmt::Expr { .. }), "{:?}", s[0]);
}
