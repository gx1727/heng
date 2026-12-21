use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-build-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

#[test]
fn build_generates_project_and_compiles() {
    let out = tmp_dir("ok");
    let src = example("valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--out",
            out.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "build 失败: {}\n{}",
        stdout,
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out.join("Cargo.toml").exists());
    assert!(out.join("src/app.rs").exists());
    assert!(out.join("src/main.rs").exists());
    assert!(out.join("target/debug/heng_app").exists(), "未产出二进制");
}

#[test]
fn build_is_idempotent() {
    let out = tmp_dir("idem");
    let src = example("valid_reserve_stock.heng");
    for _ in 0..2 {
        let o = hengc()
            .args([
                "build",
                "--out",
                out.to_str().unwrap(),
                src.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(o.status.success());
    }
}

#[test]
fn build_reports_error_on_missing_source() {
    let out = tmp_dir("missing");
    let o = hengc()
        .args(["build", "--out", out.to_str().unwrap(), "/nonexistent.heng"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
}
