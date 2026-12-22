//! `--fill` 的端到端：按缺口补测 → 覆盖率闭合 → 再跑幂等。

use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-fill-e2e").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn coverage_json(_project: &Path, tests: &Path, src: &Path) -> serde_json::Value {
    let o = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "--tests",
            tests.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success());
    serde_json::from_slice(&o.stdout).unwrap()
}

const SRC: &str = r#"
type SkuId = Id<Sku>;
type Qty = Int(min: 0);
type Ver = Int;
enum Err { Boom; }
schema { Sku { id: SkuId; qty: Qty; version: Int; } }
state St { Pending; Reserved; transitions { Pending -> Reserved; } }
rule Decrement(sku_id: SkuId, qty: Qty, ver: Ver): Result<Int, Err> {
  intent { "扣减并跃迁" }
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
fn fill_closes_coverage_gaps_and_is_idempotent() {
    let dir = tmp_dir("closure");
    let src = dir.join("app.heng");
    std::fs::write(&src, SRC).unwrap();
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

    // 只覆盖了 requires 的「已有测试」
    let tests_dir = dir.join("tests");
    std::fs::create_dir_all(&tests_dir).unwrap();
    std::fs::write(
        tests_dir.join("partial.rs"),
        "// hengc-contract: requires qty >= 1\n#[test]\nfn t() {}\n",
    )
    .unwrap();

    // 补测前：requires 已覆盖，跃迁未覆盖
    let before = coverage_json(&dir, &tests_dir, &src);
    let rule = &before["rules"][0];
    assert_eq!(rule["requires_covered"], 1, "{}", before);
    assert_eq!(rule["transitions_covered"], 0, "{}", before);

    // 按缺口补测
    let o = hengc()
        .args([
            "spec",
            "test",
            "--fill",
            tests_dir.to_str().unwrap(),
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

    // 补测后：缺口闭合
    let after = coverage_json(&dir, &tests_dir, &src);
    let rule = &after["rules"][0];
    assert_eq!(rule["transitions_covered"], 1, "{}", after);
    assert_eq!(rule["uncovered"].as_array().unwrap().len(), 0, "{}", after);

    // 幂等：再跑一次 --fill，生成文件里没有任何新的契约标记
    let o2 = hengc()
        .args([
            "spec",
            "test",
            "--fill",
            tests_dir.to_str().unwrap(),
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o2.status.success());
    let generated = std::fs::read_to_string(tests_dir.join("spec_generated.rs")).unwrap();
    assert!(
        !generated.contains("hengc-contract:"),
        "幂等：不应再生成任何标记:\n{}",
        generated
    );
}
