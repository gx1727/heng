use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_sqlite(dir: &Path, src: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, src).unwrap();
    let o = hengc()
        .args([
            "build",
            "--db",
            "sqlite",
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

/// 一条会扣减库存的规则。
const SRC: &str = r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema { Sku { id: SkuId; qty: Qty; version: Int; } }
enum E { Boom; }
rule Decrement(sku_id: SkuId, qty: Qty): Result<Int, E> {
  context { sku_before = db.Sku.get(sku_id); }
  contract {
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies sku_after.qty == sku_before.qty - qty);
  }
  effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.set_qty(id: sku_id, qty: sku_before.qty - qty) or raise E.Boom;
    } on_abort(e) { return Err(e); }
  }
}
"#;

#[test]
fn data_survives_process_restart() {
    let dir = std::env::temp_dir().join("hengc-persist-restart");
    let bin = build_sqlite(&dir, SRC);
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    // 第一次：种子 qty=1 → 扣减 1 → 0
    let o1 = Command::new(&bin)
        .env("HENG_DB_PATH", &db)
        .output()
        .unwrap();
    assert!(o1.status.success());
    let s1 = String::from_utf8_lossy(&o1.stdout);
    assert!(s1.contains("qty: 0"), "{}", s1);
    // 第二次：种子插入冲突被忽略，同一行继续扣减 → -1，version 递增
    let o2 = Command::new(&bin)
        .env("HENG_DB_PATH", &db)
        .output()
        .unwrap();
    let s2 = String::from_utf8_lossy(&o2.stdout);
    assert!(s2.contains("qty: -1"), "{}", s2);
    assert!(s2.contains("version: 3"), "{}", s2);
    assert_eq!(s2.matches("SkuRow {").count(), 1, "不应重复插入:\n{}", s2);
}

#[test]
fn optimistic_lock_conflict_leaves_data_unchanged() {
    // 规则用错误的 expected_version 更新 → 数据库拒绝 → 数据不变。
    let dir = std::env::temp_dir().join("hengc-persist-conflict");
    let bin = build_sqlite(
        &dir,
        r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema { Sku { id: SkuId; qty: Qty; version: Int; } }
enum E { Conflict; }
rule Stale(sku_id: SkuId, qty: Qty): Result<Int, E> {
  context { sku_before = db.Sku.get(sku_id); }
  contract { checks { sku_before.is_some(); } }
  effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.set_qty(id: sku_id, qty: 99, expected_version: 4242) or raise E.Conflict;
    } on_abort(e) { return Err(e); }
  }
}
"#,
    );
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    let o = Command::new(&bin)
        .env("HENG_DB_PATH", &db)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    // 版本不符 → 冲突 → rule 返回 Err
    assert!(stdout.contains("Err("), "{}", stdout);
    // 数据未被改动（种子 qty=1）
    assert!(stdout.contains("qty: 1"), "{}", stdout);
}

#[test]
fn transaction_rollback_keeps_previous_state() {
    // 事务中先写入再失败 → 回滚 → 数据回到事务前。
    let dir = std::env::temp_dir().join("hengc-persist-rollback");
    let bin = build_sqlite(
        &dir,
        r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema { Sku { id: SkuId; qty: Qty; version: Int; } }
enum E { Boom; }
rule HalfFail(sku_id: SkuId, qty: Qty): Result<Int, E> {
  context { sku_before = db.Sku.get(sku_id); }
  contract { checks { sku_before.is_some(); } }
  effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.set_qty(id: sku_id, qty: 999) or raise E.Boom;
      raise E.Boom;
    } on_abort(e) { return Err(e); }
  }
}
"#,
    );
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    let o = Command::new(&bin)
        .env("HENG_DB_PATH", &db)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("Err("), "{}", stdout);
    // 回滚后仍是种子的 qty=1，version 未变
    assert!(stdout.contains("qty: 1"), "{}", stdout);
    assert!(stdout.contains("version: 1"), "{}", stdout);
}
