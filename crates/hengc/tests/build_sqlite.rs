use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_sqlite(dir: &Path) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--db",
            "sqlite",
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
fn sqlite_build_produces_dependency() {
    let dir = std::env::temp_dir().join("hengc-sqlite-dep");
    build_sqlite(&dir);
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("rusqlite"), "{}", manifest);
}

#[test]
fn default_build_stays_dependency_free() {
    let dir = std::env::temp_dir().join("hengc-sqlite-default");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success());
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("[dependencies]"), "{}", manifest);
}

#[test]
fn sqlite_binary_persists_across_processes() {
    let dir = std::env::temp_dir().join("hengc-sqlite-persist");
    let bin = build_sqlite(&dir);
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    // 第一次运行：写入
    let o1 = Command::new(&bin)
        .env("HENG_DB_PATH", &db)
        .output()
        .unwrap();
    assert!(
        o1.status.success(),
        "第一次运行失败: {}",
        String::from_utf8_lossy(&o1.stderr)
    );
    // 第二次运行：数据仍在，且是**同一行**被继续更新（version 递增，而非新插一行）
    let o2 = Command::new(&bin)
        .env("HENG_DB_PATH", &db)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o2.stdout);
    assert!(stdout.contains("version: 3"), "{}", stdout);
    // 且只有一行（第一次插一行，第二次只更新它）
    assert_eq!(
        stdout.matches("SkuRow {").count(),
        1,
        "不应插入重复行:\n{}",
        stdout
    );
}
