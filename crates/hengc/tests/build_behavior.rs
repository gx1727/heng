use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_source(dir: &Path, src: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, src).unwrap();
    let o = hengc()
        .args([
            "build",
            "--out",
            dir.join("out").to_str().unwrap(),
            f.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "build 失败: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    dir.join("out/target/debug/heng_app")
}

#[test]
fn contract_assertions_are_embedded_in_generated_code() {
    let dir = std::env::temp_dir().join("hengc-behavior-assert");
    build_source(
        &dir,
        "type Qty = Int;
         rule R(qty: Qty) {
           contract { requires(qty >= 100); }
           impl @ai { return Ok(qty); }
         }",
    );
    let code = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(code.contains("requires violated"), "{}", code);
}

#[test]
fn check_and_ensures_assertions_are_embedded() {
    let dir = std::env::temp_dir().join("hengc-behavior-check");
    build_source(
        &dir,
        "type SkuId = Id<Sku>;
         schema { Sku { id: SkuId; qty: Int; } }
         rule R(sku_id: SkuId): Result<Int, String> {
           context { sku_before = db.Sku.get(sku_id); }
           contract {
             checks { sku_before.is_some(); }
             ensures(result.is_ok() implies sku_after.qty == sku_before.qty - 1);
           }
           effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
           impl @ai {
             transaction {
               db.Sku.set_qty(id: sku_id, qty: 1);
             } on_abort(e) { return Err(e); }
           }
         }",
    );
    let code = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(code.contains("check violated"), "{}", code);
    assert!(code.contains("ensures violated"), "{}", code);
    // after 值由写调用的实参合成
    assert!(code.contains("sku_after.qty"), "{}", code);
}

#[test]
fn failed_transaction_rolls_back_the_store() {
    let dir = std::env::temp_dir().join("hengc-behavior-rollback");
    let bin = build_source(
        &dir,
        "type SkuId = Id<Sku>;
         type Qty = Int;
         schema { Sku { id: SkuId; qty: Qty; version: Int; } }
         enum E { Boom; }
         rule R(sku_id: SkuId, qty: Qty): Result<Int, E> {
           context { sku_before = db.Sku.get(sku_id); }
           contract { checks { sku_before.is_some(); } }
           effects { write(db.Sku, by: sku_id); }
           impl @ai {
             transaction {
               db.Sku.set_qty(id: sku_id, qty: qty);
               raise E.Boom;
             } on_abort(e) { return Err(e); }
           }
         }",
    );
    let out = Command::new(bin).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    // 事务失败 → 回滚 → 种子值保持不变（qty 仍为 1）
    assert!(stdout.contains("qty: 1"), "{}", stdout);
}

#[test]
fn undeclared_table_is_not_reachable_from_generated_ctx() {
    let dir = std::env::temp_dir().join("hengc-behavior-capability");
    build_source(
        &dir,
        "type SkuId = Id<Sku>;
         schema { Sku { id: SkuId; } Account { id: Int; } }
         rule R(sku_id: SkuId) {
           effects { read(db.Sku, by: sku_id); }
           impl @ai { return Ok(true); }
         }",
    );
    let code = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(code.contains("fn sku(&mut self)"), "{}", code);
    assert!(
        !code.contains("fn account(&mut self)"),
        "未声明的表不应出现在 ctx 里:\n{}",
        code
    );
}
