use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn build_generates_function_and_call_mapping() {
    let dir = std::env::temp_dir().join("hengc-function-build");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"fnsvc\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/a.heng"),
        r#"
        type Qty = Int(min: 1);
        enum E { Bad; }
        function Doubled(qty: Qty): Qty {
          contract { requires(qty >= 1); }
          impl { return qty * 2; }
        }
        function SumTo(n: Int): Int {
          impl {
            let mut i = 0;
            let mut acc = 0;
            while (i < n) { acc = acc + i; i = i + 1; }
            return acc;
          }
        }
        rule R(qty: Qty): Result<Int, E> {
          impl { let d = Doubled(qty); let s = SumTo(3); return Ok(d + s); }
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
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let app = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(app.contains("pub fn doubled("), "{}", app);
    assert!(app.contains("pub fn sum_to("), "{}", app);
    assert!(app.contains("let mut d = doubled(qty)"), "{}", app);
    assert!(app.contains("let mut acc"), "{}", app);
    assert!(app.contains("while i < n {"), "{}", app);
}
