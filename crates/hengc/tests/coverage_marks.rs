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

fn write_tests(dir: &str, content: &str) -> String {
    let dir = std::env::temp_dir().join(dir);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("spec_generated.rs");
    std::fs::write(&p, content).unwrap();
    p.to_string_lossy().to_string()
}

#[test]
fn coverage_counts_covered_requires_from_test_artifact() {
    let tests = write_tests(
        "hengc-cov-marks",
        "// hengc-contract: requires qty >= 1\n#[test]\nfn t() {}\n",
    );
    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "--tests",
            &tests,
            &example("valid_reserve_stock.heng"),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rule = &v["rules"][0];
    assert_eq!(rule["requires_total"], 1);
    assert_eq!(rule["requires_covered"], 1, "{}", v);
    assert_eq!(rule["uncovered"].as_array().unwrap().len(), 0, "{}", v);
}

#[test]
fn coverage_reports_uncovered_requires() {
    let tests = write_tests("hengc-cov-marks2", "// 没有任何契约标记\n");
    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "--tests",
            &tests,
            &example("valid_reserve_stock.heng"),
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rule = &v["rules"][0];
    assert_eq!(rule["requires_covered"], 0, "{}", v);
    assert!(!rule["uncovered"].as_array().unwrap().is_empty(), "{}", v);
}

#[test]
fn coverage_without_tests_is_still_honest() {
    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            &example("valid_reserve_stock.heng"),
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // 没有测试产物时，不能谎称已覆盖。
    assert_eq!(v["rules"][0]["requires_covered"], 0, "{}", v);
}
