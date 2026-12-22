use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-spec-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn spec_test_generates_and_runs_tests() {
    let dir = tmp_dir("run");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    // 先生成项目，再跑 spec test。
    let b = hengc()
        .args([
            "build",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));

    let o = hengc()
        .args([
            "spec",
            "test",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "spec test 失败:\n{}\n{}",
        stdout,
        String::from_utf8_lossy(&o.stderr)
    );
    let generated = dir.join("tests/spec_generated.rs");
    assert!(generated.exists(), "未生成测试文件");
    let text = std::fs::read_to_string(&generated).unwrap();
    assert!(text.contains("#[test]"), "{}", text);
    assert!(text.contains("reserve_stock"), "{}", text);
}

#[test]
fn spec_test_fill_only_generates_missing() {
    let dir = tmp_dir("fill");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let b = hengc()
        .args([
            "build",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(b.status.success());

    // 一份只覆盖了 requires 标记的「已有」测试文件
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    let partial = dir.join("tests/partial.rs");
    std::fs::write(
        &partial,
        "// hengc-contract: requires qty >= 1\n#[test]\nfn t() {}\n",
    )
    .unwrap();

    let o = hengc()
        .args([
            "spec",
            "test",
            "--fill",
            partial.to_str().unwrap(),
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "fill 失败: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let generated = std::fs::read_to_string(dir.join("tests/spec_generated.rs")).unwrap();
    assert!(
        !generated.contains("requires_fill"),
        "已覆盖的 requires 不应再生成:\n{}",
        generated
    );
}
