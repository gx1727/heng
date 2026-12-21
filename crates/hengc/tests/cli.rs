use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn write_tmp(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-cli-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

#[test]
fn clean_file_exits_zero_and_prints_nothing() {
    let p = write_tmp("clean.heng", "type Quantity = Int(min: 1);\n");
    let out = hengc()
        .args(["check", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
}

#[test]
fn error_diagnostics_exit_one() {
    let p = write_tmp(
        "bad.heng",
        "rule A() { effects { read(db.Sku, by: id); } impl @ai { db.Sku.set_available(id: id, qty: q); } }",
    );
    let out = hengc()
        .args(["check", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("E201_UNDECLARED_EFFECT"), "{}", stdout);
}

#[test]
fn json_output_is_stable_and_parseable() {
    let p = write_tmp(
        "bad2.heng",
        "rule A() { effects { read(db.Sku, by: id); } impl @ai { db.Sku.set_available(id: id, qty: q); } }",
    );
    let out = hengc()
        .args(["check", "--format", "json", p.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("JSON 可解析");
    assert_eq!(v["summary"]["errors"], 1);
    assert_eq!(v["diagnostics"][0]["code"], "E201_UNDECLARED_EFFECT");
    assert_eq!(v["diagnostics"][0]["severity"], "error");
    assert_eq!(v["diagnostics"][0]["rule"], "A");
    // 稳定性：两次运行输出逐字节一致
    let out2 = hengc()
        .args(["check", "--format", "json", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(stdout.as_bytes(), out2.stdout.as_slice());
}

#[test]
fn no_arguments_in_empty_dir_is_usage_error() {
    let dir = std::env::temp_dir().join("hengc-cli-empty");
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(&dir).unwrap() {
        let _ = std::fs::remove_file(e.unwrap().path());
    }
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(&dir);
    let out = c.arg("check").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn unknown_subcommand_is_usage_error() {
    let out = hengc().arg("frobnicate").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
