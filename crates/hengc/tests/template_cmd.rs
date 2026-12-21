use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-template-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_rule_writes_template() {
    let dir = tmp_dir("new");
    let o = hengc()
        .args([
            "new",
            "rule",
            "--name",
            "ReserveStock",
            "--in",
            dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let f = dir.join("ReserveStock.heng");
    assert!(f.exists());
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("rule ReserveStock("), "{}", text);
    assert!(text.contains("intent {"), "{}", text);
    assert!(text.contains("contract {"), "{}", text);
    assert!(text.contains("effects {"), "{}", text);
    assert!(text.contains("impl @ai"), "{}", text);
}

#[test]
fn generated_template_passes_its_own_checker() {
    let dir = tmp_dir("checked");
    let o = hengc()
        .args([
            "new",
            "rule",
            "--name",
            "ReserveStock",
            "--in",
            dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success());
    let f = dir.join("ReserveStock.heng");
    let c = hengc()
        .args(["check", f.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&c.stdout);
    assert!(stdout.is_empty(), "模板应零诊断，得到: {}", stdout);
}

#[test]
fn existing_file_is_not_overwritten() {
    let dir = tmp_dir("exists");
    let f = dir.join("ReserveStock.heng");
    std::fs::write(&f, "// 已有内容\n").unwrap();
    let o = hengc()
        .args([
            "new",
            "rule",
            "--name",
            "ReserveStock",
            "--in",
            dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "// 已有内容\n");
}
