use std::path::Path;

use hengc::checks::check_source;
use hengc::diagnostic::codes;

fn example(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读取 {} 失败: {}", p.display(), e))
}

fn codes_in(name: &str) -> Vec<String> {
    check_source(&example(name))
        .into_iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn valid_reserve_stock_has_no_diagnostics() {
    let diags = check_source(&example("valid_reserve_stock.heng"));
    assert!(diags.is_empty(), "期望零诊断, 得到 {:#?}", diags);
}

#[test]
fn e101_example_reports_invalid_transition() {
    assert!(codes_in("e101_invalid_transition.heng")
        .contains(&codes::E101_INVALID_TRANSITION.to_string()));
}

#[test]
fn e201_example_reports_undeclared_effect() {
    assert!(codes_in("e201_undeclared_effect.heng")
        .contains(&codes::E201_UNDECLARED_EFFECT.to_string()));
}

#[test]
fn e301_example_reports_unsafe_transaction_exit() {
    assert!(codes_in("e301_unsafe_transaction_exit.heng")
        .contains(&codes::E301_UNSAFE_TRANSACTION_EXIT.to_string()));
}

#[test]
fn e405_example_reports_missing_after_snapshot() {
    assert!(codes_in("e405_after_snapshot_missing.heng")
        .contains(&codes::E405_AFTER_SNAPSHOT_MISSING.to_string()));
}

#[test]
fn malformed_example_does_not_panic() {
    let _ = check_source(&example("malformed.heng"));
}

#[test]
fn e404_example_reports_unsatisfiable_requires() {
    assert!(codes_in("e404_unsatisfiable_requires.heng")
        .contains(&codes::E404_REQUIRES_UNSATISFIABLE.to_string()));
}
