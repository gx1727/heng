use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_to(dir: &Path, source: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(source);
    let o = hengc()
        .args([
            "build",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "build 失败:\n{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    dir.join("target/debug/heng_app")
}

#[test]
fn generated_binary_runs_and_lists_api() {
    let dir = std::env::temp_dir().join("hengc-e2e-api");
    let bin = build_to(&dir, "valid_reserve_stock.heng");
    let out = Command::new(bin).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Heng API"), "{}", stdout);
    assert!(stdout.contains("ReserveStock"), "{}", stdout);
    assert!(stdout.contains("ReservationStatus"), "{}", stdout);
}

#[test]
fn generated_project_has_no_external_dependencies() {
    let dir = std::env::temp_dir().join("hengc-e2e-deps");
    build_to(&dir, "valid_reserve_stock.heng");
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("[dependencies]"), "{}", manifest);
}

#[test]
fn malformed_source_does_not_break_build() {
    let dir = std::env::temp_dir().join("hengc-e2e-bad");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("bad.heng");
    std::fs::write(&src, "rule Broken( { impl @ai { let x = ").unwrap();
    let o = hengc()
        .args([
            "build",
            "--out",
            dir.join("out").to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    // 畸形输入不得让 hengc 崩溃（必须是正常退出码，不能是信号）
    assert!(
        o.status.code().is_some(),
        "hengc 因信号退出: {:?}",
        o.status
    );
}

#[test]
fn generated_binary_is_a_native_executable() {
    let dir = std::env::temp_dir().join("hengc-e2e-native");
    let bin = build_to(&dir, "valid_reserve_stock.heng");
    let bytes = std::fs::read(&bin).unwrap();
    assert!(bytes.len() > 4, "二进制过小");
    // ELF 魔数
    assert_eq!(
        &bytes[0..4],
        &[0x7f, b'E', b'L', b'F'],
        "不是 ELF 可执行文件"
    );
}
