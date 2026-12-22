//! PostgreSQL 后端的端到端测试：持久化、乐观锁、事务回滚。
//!
//! 需要 PG：通过 `HENG_PG_URL` 提供连接串（例如
//! `host=localhost port=55432 user=postgres password=heng dbname=heng`）。
//! 未设置该环境变量时测试**跳过**（不失败）。
//!
//! 各测试使用不同的实体名（表名），避免互相污染。

use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn pg_url() -> Option<String> {
    std::env::var("HENG_PG_URL").ok()
}

/// 每次运行用唯一的实体名（表名），避免上一次运行留下的数据影响断言。
fn unique_tag(prefix: &str) -> String {
    format!("{}{}", prefix, std::process::id())
}

fn build_postgres(dir: &Path, src: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, src).unwrap();
    let o = hengc()
        .args([
            "build",
            "--db",
            "postgres",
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
fn pg_persists_across_processes() {
    let url = match pg_url() {
        Some(u) => u,
        None => {
            eprintln!("跳过：未设置 HENG_PG_URL");
            return;
        }
    };
    let dir = std::env::temp_dir().join("hengc-pg-persist");
    let ent = unique_tag("PgSkuPersist");
    let src = format!(
        r#"
type PgSkuId = Id<{ent}>;
type PgQty = Int;
schema {{ {ent} {{ id: PgSkuId; qty: PgQty; version: Int; }} }}
enum PgErr {{ Boom; }}
rule PgDecrement(sku_id: PgSkuId, qty: PgQty): Result<Int, PgErr> {{
  context {{ sku_before = db.{ent}.get(sku_id); }}
  contract {{
    checks {{ sku_before.is_some(); }}
    ensures(result.is_ok() implies sku_after.qty == sku_before.qty - qty);
  }}
  effects {{ read(db.{ent}, by: sku_id); write(db.{ent}, by: sku_id); }}
  impl @ai {{
    transaction {{
      db.{ent}.set_qty(id: sku_id, qty: sku_before.qty - qty) or raise PgErr.Boom;
    }} on_abort(e) {{ return Err(e); }}
  }}
}}
"#,
        ent = ent
    );
    let bin = build_postgres(&dir, &src);
    // 第一次：种子 qty=1 → 扣减 1 → 0，version 2
    let o1 = Command::new(&bin)
        .env("HENG_PG_URL", &url)
        .output()
        .unwrap();
    assert!(
        o1.status.success(),
        "第一次运行失败: {}",
        String::from_utf8_lossy(&o1.stderr)
    );
    let s1 = String::from_utf8_lossy(&o1.stdout);
    assert!(s1.contains("qty: 0"), "{}", s1);

    // 第二次：数据仍在同一行（version 递增），而非新插一行
    let o2 = Command::new(&bin)
        .env("HENG_PG_URL", &url)
        .output()
        .unwrap();
    let s2 = String::from_utf8_lossy(&o2.stdout);
    assert!(s2.contains("version: 3"), "{}", s2);
    assert_eq!(
        s2.matches(&format!("{}Row {{", ent)).count(),
        1,
        "不应插入重复行:\n{}",
        s2
    );
}

#[test]
fn pg_optimistic_lock_conflict_leaves_data_unchanged() {
    let url = match pg_url() {
        Some(u) => u,
        None => {
            eprintln!("跳过：未设置 HENG_PG_URL");
            return;
        }
    };
    let dir = std::env::temp_dir().join("hengc-pg-conflict");
    let ent = unique_tag("PgStale");
    let src = format!(
        r#"
type PgStaleId = Id<{ent}>;
type PgQty = Int;
schema {{ {ent} {{ id: PgStaleId; qty: PgQty; version: Int; }} }}
enum PgErr2 {{ Conflict; }}
rule PgStaleRule(sku_id: PgStaleId, qty: PgQty): Result<Int, PgErr2> {{
  context {{ sku_before = db.{ent}.get(sku_id); }}
  contract {{ checks {{ sku_before.is_some(); }} }}
  effects {{ read(db.{ent}, by: sku_id); write(db.{ent}, by: sku_id); }}
  impl @ai {{
    transaction {{
      db.{ent}.set_qty(id: sku_id, qty: 99, expected_version: 4242) or raise PgErr2.Conflict;
    }} on_abort(e) {{ return Err(e); }}
  }}
}}
"#,
        ent = ent
    );
    let bin = build_postgres(&dir, &src);
    let o = Command::new(&bin)
        .env("HENG_PG_URL", &url)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("Err("), "{}", stdout);
    assert!(stdout.contains("qty: 1"), "{}", stdout);
}

#[test]
fn pg_transaction_rollback_keeps_previous_state() {
    let url = match pg_url() {
        Some(u) => u,
        None => {
            eprintln!("跳过：未设置 HENG_PG_URL");
            return;
        }
    };
    let dir = std::env::temp_dir().join("hengc-pg-rollback");
    let ent = unique_tag("PgRoll");
    let src = format!(
        r#"
type PgRollId = Id<{ent}>;
type PgQty = Int;
schema {{ {ent} {{ id: PgRollId; qty: PgQty; version: Int; }} }}
enum PgErr3 {{ Boom; }}
rule PgHalfFail(sku_id: PgRollId, qty: PgQty): Result<Int, PgErr3> {{
  context {{ sku_before = db.{ent}.get(sku_id); }}
  contract {{ checks {{ sku_before.is_some(); }} }}
  effects {{ read(db.{ent}, by: sku_id); write(db.{ent}, by: sku_id); }}
  impl @ai {{
    transaction {{
      db.{ent}.set_qty(id: sku_id, qty: 999) or raise PgErr3.Boom;
      raise PgErr3.Boom;
    }} on_abort(e) {{ return Err(e); }}
  }}
}}
"#,
        ent = ent
    );
    let bin = build_postgres(&dir, &src);
    let o = Command::new(&bin)
        .env("HENG_PG_URL", &url)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("Err("), "{}", stdout);
    assert!(stdout.contains("qty: 1"), "{}", stdout);
    assert!(stdout.contains("version: 1"), "{}", stdout);
}
