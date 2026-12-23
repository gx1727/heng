use hengc::checks::service::check_service;
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn codes(src: &str) -> Vec<String> {
    let h = build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program());
    check_service(&h)
        .into_iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn unknown_rule_is_e604() {
    assert!(codes("service S { route GET /a -> NoSuchRule; }")
        .contains(&"E604_UNKNOWN_RULE".to_string()));
}

#[test]
fn duplicate_route_is_e605() {
    let c = codes("rule R() { impl @ai {} } service S { route GET /a -> R; route GET /a -> R; }");
    assert!(c.contains(&"E605_DUPLICATE_ROUTE".to_string()));
}

#[test]
fn same_rule_two_routes_is_e606() {
    let c = codes("rule R() { impl @ai {} } service S { route GET /a -> R; route POST /b -> R; }");
    assert!(c.contains(&"E606_RULE_ROUTED_TWICE".to_string()));
}

#[test]
fn unmapped_error_variant_is_e607() {
    let c = codes(
        "enum E { A; B; } rule R(): Result<Int, E> { impl @ai { return Err(E.B); } } service S { route GET /a -> R { error A -> 409; } }",
    );
    assert!(c.contains(&"E607_ERROR_VARIANT_UNMAPPED".to_string()));
}

#[test]
fn illegal_status_is_e608() {
    let c = codes(
        "enum E { A; } rule R(): Result<Int, E> { impl @ai {} } service S { route GET /a -> R { error A -> 999; } }",
    );
    assert!(c.contains(&"E608_INVALID_STATUS".to_string()));
}

#[test]
fn unbound_param_is_e603() {
    let c = codes("rule R(qty: Int) { impl @ai {} } service S { route GET /a -> R; }");
    assert!(c.contains(&"E603_PARAM_BINDING_INVALID".to_string()));
}

#[test]
fn illegal_method_is_e602() {
    let c = codes("rule R() { impl @ai {} } service S { route FETCH /a -> R; }");
    assert!(c.contains(&"E602_INVALID_ROUTE".to_string()));
}

#[test]
fn non_bindable_param_type_is_e610() {
    let c = codes(
        "schema { Order { id: Int; } } rule R(o: Order) { impl @ai {} } service S { route GET /a -> R { body o: Order; } }",
    );
    assert!(c.contains(&"E610_PARAM_TYPE_NOT_BINDABLE".to_string()));
}

#[test]
fn clean_service_has_no_diagnostics() {
    let c = codes(
        "enum E { A; } rule R(id: Id<Order>, qty: Int): Result<Int, E> { impl @ai {} } service S { route POST /orders/{id} -> R { path id: Id<Order>; body qty: Int; error A -> 409; } }",
    );
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn cli_check_reports_service_diagnostics() {
    let dir: PathBuf = std::env::temp_dir().join("hengc-service-check-cli");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("svc.heng");
    std::fs::write(
        &file,
        "rule R() { impl @ai {} } service S { route GET /a -> NoSuchRule; }",
    )
    .unwrap();
    let out = hengc()
        .args(["check", file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("E604_UNKNOWN_RULE"), "{}", stdout);
}

#[test]
fn cli_check_accepts_clean_service() {
    let dir: PathBuf = std::env::temp_dir().join("hengc-service-check-cli-ok");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("svc.heng");
    std::fs::write(
        &file,
        "enum E { A; } rule R(qty: Int): Result<Int, E> { impl @ai {} } service S { route POST /orders -> R { body qty: Int; error A -> 409; } }",
    )
    .unwrap();
    let out = hengc()
        .args(["check", file.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}
