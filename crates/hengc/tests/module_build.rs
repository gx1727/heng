use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn qualified_imports_build_and_run() {
    let dir = std::env::temp_dir().join("hengc-module-build");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"modbuild\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/models.heng\", \"src/rules.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/models.heng"),
        r#"
        pub type Qty = Int(min: 1);
        pub enum E { Bad; }
        pub state St { A; B; transitions { A -> B; } }
        pub function Doubled(q: Qty): Qty { impl { return q * 2; } }
        "#,
    )
    .unwrap();
    std::fs::write(
        dir.join("src/rules.heng"),
        r#"
        import models as m;
        rule R(q: m.Qty): Result<m.Qty, m.E> {
          impl {
            let d = m.Doubled(q);
            return Ok(d);
          }
        }
        "#,
    )
    .unwrap();
    let out = hengc()
        .args([
            "build",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
            "--out",
            dir.join("out").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(dir.join("out/target/debug/modbuild"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    // 默认参数 q = 1 → Doubled(1) = 2
    assert!(stdout.contains("rule R => Ok(2)"), "{}", stdout);
}
