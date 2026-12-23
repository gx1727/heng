use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

const RULE: &str = r#"
type SkuId = Id<Sku>;
type Qty = Int(min: 1);
enum OrderError { OutOfStock; }
schema { Sku { id: SkuId; available_qty: Qty; version: Int; } }
rule PlaceOrder(sku_id: SkuId, qty: Qty): Result<Int, OrderError> {
  contract { requires(qty >= 1); }
  effects { write(db.Sku, by: sku_id, max_rows: 1, versioned); }
  impl @ai { db.Sku.set_available(id: sku_id, available_qty: qty, expected_version: 1); return Ok(qty); }
}
service Orders { route POST /orders/{sku_id} -> PlaceOrder { path sku_id: SkuId; body qty: Qty; error OutOfStock -> 409; } }
"#;

fn build(dir: &Path, toml: &str, hooks: Option<&str>) -> std::process::Output {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("heng.toml"), toml).unwrap();
    std::fs::write(dir.join("src/a.heng"), RULE).unwrap();
    if let Some(h) = hooks {
        std::fs::write(dir.join("src/hooks.rs"), h).unwrap();
    }
    hengc()
        .args([
            "build",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
            "--out",
            dir.join("out").to_str().unwrap(),
        ])
        .output()
        .unwrap()
}

#[test]
fn build_copies_hooks_and_generates_call_site() {
    let dir = std::env::temp_dir().join("hengc-hooks");
    let out = build(
        &dir,
        "[project]\nname = \"hooksvc\"\nentry = \"auto\"\n\n[service]\nmiddleware = \"src/hooks.rs\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
        Some(
            "use hooksvc::runtime_http::{Request, Response};\npub fn before_request(_req: &Request) -> Option<Response> { None }\n",
        ),
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("out/src/hooks.rs").exists());
    let app = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(app.contains("before_request"), "{}", app);
    let lib_rs = std::fs::read_to_string(dir.join("out/src/lib.rs")).unwrap();
    assert!(lib_rs.contains("pub mod hooks;"), "{}", lib_rs);
}

#[test]
fn build_without_hooks_has_no_hook_call() {
    let dir = std::env::temp_dir().join("hengc-nohooks");
    let out = build(
        &dir,
        "[project]\nname = \"nohooksvc\"\nentry = \"auto\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
        None,
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.join("out/src/hooks.rs").exists());
    let app = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(!app.contains("before_request"), "{}", app);
}
