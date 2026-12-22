//! 回归：`transition(...)` 调用必须能生成可编译、可运行的代码。
//!
//! 修复前：codegen 把 `transition(cur, Target, expected_version: v)` 当普通函数调用
//! 生成（具名参数 `name: value` 不是合法 Rust），生成代码编译不过。

use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

const SRC: &str = r#"
type SkuId = Id<Sku>;
type Qty = Int(min: 0);
type Ver = Int;
enum Err { Boom; }
schema { Sku { id: SkuId; qty: Qty; version: Int; } }
state St { Pending; Reserved; transitions { Pending -> Reserved; } }
rule Decrement(sku_id: SkuId, qty: Qty, ver: Ver): Result<Int, Err> {
  context { sku_before = db.Sku.get(sku_id); }
  contract {
    requires(qty >= 1);
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies sku_after.qty == sku_before.qty - qty);
  }
  effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.set_qty(id: sku_id, qty: sku_before.qty - qty) or raise Err.Boom;
      transition(St.Pending, St.Reserved, expected_version: ver);
    } on_abort(e) { return Err(e); }
  }
}
"#;

#[test]
fn transition_call_compiles_and_runs() {
    let dir = std::env::temp_dir().join("hengc-transition");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, SRC).unwrap();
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
    let bin = dir.join("out/target/debug/heng_app");
    let run = Command::new(bin).output().unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains("rule Decrement"), "{}", stdout);
}
