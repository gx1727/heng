//! 端到端：`function` + 循环生成的原生程序真的能跑出正确结果。

use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn built_program_runs_function_with_loops() {
    let dir = std::env::temp_dir().join("hengc-function-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"fnrun\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/a.heng"),
        r#"
        enum E { Bad; }
        function SumWhile(n: Int): Int {
          impl {
            let mut i = 0;
            let mut acc = 0;
            while (i < n) { acc = acc + i; i = i + 1; }
            return acc;
          }
        }
        function SumFor(n: Int): Int {
          impl {
            let mut acc = 0;
            for i in 0..n { acc = acc + i; }
            return acc;
          }
        }
        function Clamped(acc: Int): Int {
          impl {
            let mut x = acc;
            for i in 0..100 {
              if (x > 10) { break; }
              if (i == 0) { continue; }
              x = x + 1;
            }
            return x;
          }
        }
        rule Total(): Result<Int, E> {
          impl {
            let a = SumWhile(3);
            let b = SumFor(3);
            return Ok(a + b);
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
    let run = Command::new(dir.join("out/target/debug/fnrun"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    // SumWhile(3) = 0+1+2 = 3；SumFor(3) = 3；rule Total 打印 `rule Total => Ok(6)`
    assert!(stdout.contains("rule Total => Ok(6)"), "{}", stdout);
}
