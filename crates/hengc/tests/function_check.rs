use hengc::checks::check_ast;
use hengc::checks::function::{
    check_function_files, check_function_program, check_function_purity, check_loops,
};
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn ast(src: &str) -> hengc::ast::ProgramAst {
    Parser::new(Lexer::new(src).tokenize()).parse_program()
}

fn purity_codes(src: &str) -> Vec<String> {
    let mut d = Vec::new();
    check_function_purity(&ast(src), &mut d);
    d.into_iter().map(|x| x.code.to_string()).collect()
}

fn program_codes(src: &str) -> Vec<String> {
    let h = build_hir(&ast(src));
    check_function_program(&h)
        .into_iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn db_call_in_function_is_e701() {
    let c = purity_codes("function F(): Int { impl { let x = db.Sku.get(1); return 1; } }");
    assert!(c.contains(&"E701_IMPURE_FUNCTION".to_string()), "{:?}", c);
}

#[test]
fn transaction_in_function_is_e701() {
    let c = purity_codes(
        "function F(): Int { impl { transaction { let x = 1; } on_abort(e) { return Err(e); } return 1; } }",
    );
    assert!(c.contains(&"E701_IMPURE_FUNCTION".to_string()), "{:?}", c);
}

#[test]
fn outbox_in_function_is_e701() {
    let c = purity_codes(
        "function F(): Int { impl { outbox.enqueue(event.X(1)) or raise E.Bad; return 1; } }",
    );
    assert!(c.contains(&"E701_IMPURE_FUNCTION".to_string()), "{:?}", c);
}

#[test]
fn function_block_violations_are_e703() {
    let c =
        purity_codes("function F(): Int { effects { read(db.S, by: id); } impl { return 1; } }");
    assert!(
        c.contains(&"E703_FUNCTION_HAS_EFFECTS".to_string()),
        "{:?}",
        c
    );
    let c = purity_codes(
        "function F(): Int { context { s_before: Option<S> = db.S.get(id); } impl { return 1; } }",
    );
    assert!(
        c.contains(&"E703_FUNCTION_HAS_EFFECTS".to_string()),
        "{:?}",
        c
    );
}

#[test]
fn function_calling_rule_is_e702() {
    let c = program_codes(
        "rule R(): Result<Int, E> { impl { return Ok(1); } } function F(): Int { impl { return R(); } }",
    );
    assert!(
        c.contains(&"E702_FUNCTION_CALLS_RULE".to_string()),
        "{:?}",
        c
    );
}

#[test]
fn break_outside_loop_is_e704() {
    let mut d = Vec::new();
    check_loops(
        &ast("rule R(): Result<Int, E> { impl { break; return Ok(1); } }"),
        &mut d,
    );
    assert!(
        d.iter().any(|x| x.code == "E704_LOOP_CONTROL_OUTSIDE_LOOP"),
        "{:?}",
        d
    );
}

#[test]
fn break_inside_loop_is_fine() {
    let mut d = Vec::new();
    check_loops(
        &ast("function F(): Int { impl { while (x) { break; } return 1; } }"),
        &mut d,
    );
    assert!(d.is_empty(), "{:?}", d);
}

#[test]
fn rule_loop_body_db_call_still_reported() {
    // Review Focus #3：循环体内的 db 写必须仍被 E201 抓到。
    let diags = check_ast(&ast(r#"rule R(): Result<Int, E> {
             impl { while (x) { db.Sku.set_available(id: 1, available_qty: 2); } return Ok(1); }
           }"#));
    assert!(
        diags.iter().any(|d| d.code == "E201_UNDECLARED_EFFECT"),
        "{:?}",
        diags
    );
}

#[test]
fn cross_file_function_calling_rule_is_e702() {
    let dir = std::env::temp_dir().join("hengc-function-check");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.heng");
    let b = dir.join("b.heng");
    std::fs::write(&a, "rule R(): Result<Int, E> { impl { return Ok(1); } }").unwrap();
    std::fs::write(&b, "function F(): Int { impl { return R(); } }").unwrap();
    let c: Vec<String> = check_function_files(&[a, b])
        .into_iter()
        .map(|d| d.code.to_string())
        .collect();
    assert!(
        c.contains(&"E702_FUNCTION_CALLS_RULE".to_string()),
        "{:?}",
        c
    );
}

#[test]
fn clean_function_called_by_rule_has_no_diagnostics() {
    let src = r#"
        type Qty = Int(min: 1);
        function Doubled(qty: Qty): Qty { impl { return qty * 2; } }
        rule R(qty: Qty): Result<Int, E> { impl { let x = Doubled(qty); return Ok(x); } }
    "#;
    assert!(purity_codes(src).is_empty());
    assert!(program_codes(src).is_empty());
    let mut d = Vec::new();
    check_loops(&ast(src), &mut d);
    assert!(d.is_empty());
}
