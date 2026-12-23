use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-project-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_project_creates_skeleton() {
    let dir = tmp_dir("new_project");
    let out = hengc()
        .args([
            "new",
            "project",
            "--name",
            "orders",
            "--in",
            dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(dir.join("heng.toml").exists());
    assert!(dir.join("src/main.heng").exists());
    let toml = std::fs::read_to_string(dir.join("heng.toml")).unwrap();
    assert!(toml.contains("[project]"));
    assert!(toml.contains("name = \"orders\""));
}

#[test]
fn check_uses_project_sources() {
    let dir = tmp_dir("check_project");
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"p\"\ndb = \"memory\"\nentry = \"auto\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.heng"), "type Quantity = Int(min: 1);\n").unwrap();
    let out = hengc()
        .args([
            "check",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn invalid_project_reports_e601() {
    let dir = tmp_dir("bad_project");
    std::fs::write(dir.join("heng.toml"), "[project]\nname = \"p\"\nnope = 1\n").unwrap();
    let out = hengc()
        .args([
            "check",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("E601_PROJECT_INVALID"), "{}", stdout);
}

#[test]
fn project_and_files_are_mutually_exclusive() {
    let dir = tmp_dir("exclusive");
    std::fs::write(dir.join("heng.toml"), "[project]\nname = \"p\"\n").unwrap();
    let out = hengc()
        .args([
            "check",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
            "a.heng",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--project 与文件路径不能同时使用"));
}
