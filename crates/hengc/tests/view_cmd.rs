use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn example(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
        .to_string_lossy()
        .to_string()
}

#[test]
fn view_arch_prints_markdown() {
    let out = hengc()
        .args(["view", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("契约架构视图"), "{}", stdout);
    assert!(stdout.contains("ReserveStock"), "{}", stdout);
}

#[test]
fn view_impl_prints_evidence() {
    let out = hengc()
        .args([
            "view",
            "--mode",
            "impl",
            &example("valid_reserve_stock.heng"),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("实现与证据视图"), "{}", stdout);
    assert!(stdout.contains("requires 覆盖"), "{}", stdout);
}

#[test]
fn view_output_is_deterministic() {
    let a = hengc()
        .args(["view", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    let b = hengc()
        .args(["view", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert_eq!(a.stdout, b.stdout);
}

#[test]
fn impact_lists_affected_rules() {
    let out = hengc()
        .args(["impact", "Sku", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ReserveStock"), "{}", stdout);
}
