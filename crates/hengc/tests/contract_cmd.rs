use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn write_tmp(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-contract-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

#[test]
fn contract_command_reports_verdicts() {
    let p = write_tmp(
        "c.heng",
        "type Qty = Int(min: 0);\nrule A(qty: Qty) { contract { requires(qty >= 5); requires(qty <= -1); } impl @ai {} }",
    );
    let out = hengc()
        .args(["contract", "--format", "json", p.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("JSON 可解析");
    assert_eq!(v["summary"]["runtime"], 1);
    assert_eq!(v["summary"]["unsatisfiable"], 1);
    assert_eq!(v["rules"][0]["rule"], "A");
    assert_eq!(v["rules"][0]["requires"][0]["verdict"], "runtime");
    assert_eq!(v["rules"][0]["requires"][1]["verdict"], "unsatisfiable");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn contract_command_text_output_is_stable() {
    let p = write_tmp(
        "c2.heng",
        "type Qty = Int(min: 1);\nrule A(qty: Qty) { contract { requires(qty >= 1); } impl @ai {} }",
    );
    let out = hengc()
        .args(["contract", p.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("satisfied"), "{}", stdout);
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn contract_command_json_is_byte_stable() {
    let p = write_tmp(
        "c3.heng",
        "type Qty = Int(min: 0);\nrule A(qty: Qty) { contract { requires(qty >= 5); } impl @ai {} }",
    );
    let out1 = hengc()
        .args(["contract", "--format", "json", p.to_str().unwrap()])
        .output()
        .unwrap();
    let out2 = hengc()
        .args(["contract", "--format", "json", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out1.stdout.as_slice(), out2.stdout.as_slice());
}

#[test]
fn check_command_still_works_after_contract_added() {
    let p = write_tmp(
        "c4.heng",
        "rule A() { effects { read(db.Sku, by: id); } impl @ai { db.Sku.set_x(id: id); } }",
    );
    let out = hengc()
        .args(["check", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("E201_UNDECLARED_EFFECT"));
}
