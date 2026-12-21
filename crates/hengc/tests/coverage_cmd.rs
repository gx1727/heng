use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn coverage_reports_uncovered_write() {
    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "examples/e201_undeclared_effect.heng",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON 可解析");
    let rules = v["rules"].as_array().unwrap();
    assert!(!rules.is_empty());
    // 未被 ensures 覆盖的写操作要报出来
    assert!(!v["gaps"].as_array().unwrap().is_empty(), "{}", v);
}

#[test]
fn coverage_output_is_deterministic() {
    let a = hengc()
        .args(["coverage", "examples/valid_reserve_stock.heng"])
        .output()
        .unwrap();
    let b = hengc()
        .args(["coverage", "examples/valid_reserve_stock.heng"])
        .output()
        .unwrap();
    assert_eq!(a.stdout, b.stdout);
}

#[test]
fn coverage_marks_covered_write() {
    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "examples/valid_reserve_stock.heng",
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let writes = v["rules"][0]["writes"].as_array().unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0]["covered"], true, "{}", v);
}
