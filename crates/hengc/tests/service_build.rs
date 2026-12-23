use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn write_project(dir: &Path, toml: &str, sources: &[(&str, &str)]) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("heng.toml"), toml).unwrap();
    for (name, content) in sources {
        let p = dir.join("src").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }
}

#[test]
fn build_generates_service_project_with_routes() {
    let dir = std::env::temp_dir().join("hengc-service-build");
    let _ = std::fs::remove_dir_all(&dir);
    write_project(
        &dir,
        "[project]\nname = \"ordersvc\"\nentry = \"auto\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
        &[(
            "a.heng",
            r#"
        type SkuId = Id<Sku>;
        type Qty = Int(min: 1);
        enum OrderError { OutOfStock; }
        schema { Sku { id: SkuId; available_qty: Int; } }
        rule PlaceOrder(sku_id: SkuId, qty: Qty): Result<Int, OrderError> {
          contract { requires(qty >= 1); }
          effects { write(db.Sku, by: sku_id, max_rows: 1, versioned); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: qty); return Ok(qty); }
        }
        service Orders { route POST /orders/{sku_id} -> PlaceOrder { path sku_id: SkuId; body qty: Qty; error OutOfStock -> 409; } }
    "#,
        )],
    );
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
    assert!(app.contains("ROUTES"), "{}", app);
    assert!(
        app.contains("impl crate::runtime_http::Dispatch for App"),
        "{}",
        app
    );
    let main_rs = std::fs::read_to_string(dir.join("out/src/main.rs")).unwrap();
    assert!(main_rs.contains("serve_listener"), "{}", main_rs);
    assert!(dir.join("out/src/runtime_http.rs").exists());
    let lib_rs = std::fs::read_to_string(dir.join("out/src/lib.rs")).unwrap();
    assert!(lib_rs.contains("pub mod runtime_http;"), "{}", lib_rs);
    let cargo_toml = std::fs::read_to_string(dir.join("out/Cargo.toml")).unwrap();
    assert!(cargo_toml.contains("name = \"ordersvc\""), "{}", cargo_toml);
}

#[test]
fn optional_body_param_may_be_omitted() {
    let dir = std::env::temp_dir().join("hengc-service-build-opt");
    let _ = std::fs::remove_dir_all(&dir);
    write_project(
        &dir,
        "[project]\nname = \"optsvc\"\nentry = \"auto\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
        &[(
            "a.heng",
            r#"
        type SkuId = Id<Sku>;
        type Qty = Int(min: 1);
        enum OrderError { OutOfStock; }
        schema { Sku { id: SkuId; available_qty: Int; } }
        rule PlaceOrder(sku_id: SkuId, qty: Qty, note: Option<String>): Result<Int, OrderError> {
          contract { requires(qty >= 1); }
          effects { write(db.Sku, by: sku_id, max_rows: 1, versioned); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: qty); return Ok(qty); }
        }
        service Orders { route POST /orders/{sku_id} -> PlaceOrder { path sku_id: SkuId; body qty: Qty; body note: Option<String>; error OutOfStock -> 409; } }
    "#,
        )],
    );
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
    // 可选参数缺失时不报 400，而是当成 None。
    assert!(
        app.contains("None => &crate::runtime_http::Json::Null"),
        "{}",
        app
    );
}
