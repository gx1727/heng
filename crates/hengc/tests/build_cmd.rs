use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-build-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

#[test]
fn build_generates_project_and_compiles() {
    let out = tmp_dir("ok");
    let src = example("valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--out",
            out.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "build 失败: {}\n{}",
        stdout,
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out.join("Cargo.toml").exists());
    assert!(out.join("src/app.rs").exists());
    assert!(out.join("src/main.rs").exists());
    assert!(out.join("target/debug/heng_app").exists(), "未产出二进制");
}

#[test]
fn build_is_idempotent() {
    let out = tmp_dir("idem");
    let src = example("valid_reserve_stock.heng");
    for _ in 0..2 {
        let o = hengc()
            .args([
                "build",
                "--out",
                out.to_str().unwrap(),
                src.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(o.status.success());
    }
}

#[test]
fn build_reports_error_on_missing_source() {
    let out = tmp_dir("missing");
    let o = hengc()
        .args(["build", "--out", out.to_str().unwrap(), "/nonexistent.heng"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn build_rejects_static_errors_before_writing_project() {
    let cases = [
        (
            "invalid-transition",
            r#"
state ReservationStatus {
  Pending;
  Reserved;

  transitions {
    Pending -> Reserved;
  }
}

rule BadTransition() {
  effects { write(db.StockReservation, by: order_id); }
  impl @ai {
    transaction {
      db.StockReservation.insert(order_id: order_id)
        or raise ReserveError.Conflict;
    } on_abort(err) {
      return Err(err);
    }
    transition(res.status, Consumed, expected_version: res.version);
  }
}
"#,
            "E101_INVALID_TRANSITION",
        ),
        (
            "undeclared-effect",
            r#"
rule UndeclaredWrite() {
  effects {
    read(db.Sku, by: sku_id);
  }
  impl @ai {
    db.Sku.set_available(id: sku_id, available_qty: next_qty);
  }
}
"#,
            "E201_UNDECLARED_EFFECT",
        ),
        (
            "unsafe-transaction-exit",
            r#"
rule UnsafeExit() {
  effects {
    write(db.Sku, by: sku_id, max_rows: 1);
  }
  impl @ai {
    transaction {
      db.Sku.set_available(id: sku_id, available_qty: next_qty)
        or raise ReserveError.Conflict;
      return Err(ReserveError.Conflict);
    } on_abort(err) {
      return Err(err);
    }
  }
}
"#,
            "E301_UNSAFE_TRANSACTION_EXIT",
        ),
        (
            "unverifiable-contract",
            r#"
rule A() {
  contract { ensures(result.is_err() implies wallet_after.balance == 0); }
  effects { write(db.Account, by: account_id); }
  impl @ai {}
}
"#,
            "E401_CONTRACT_UNVERIFIABLE",
        ),
        (
            "after-without-write",
            r#"
rule MissingWrite() {
  contract { ensures(result.is_ok() implies sku_after.qty == 0); }
  impl @ai {}
}
"#,
            "E405_AFTER_SNAPSHOT_MISSING",
        ),
    ];

    for (name, source, expected_code) in cases {
        let root = tmp_dir(name);
        let src = root.join("input.heng");
        let out = root.join("out");
        std::fs::write(&src, source).unwrap();

        let check = hengc()
            .args(["check", src.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(check.status.code(), Some(1), "{name}: check 应拒绝错误源码");
        assert!(
            String::from_utf8_lossy(&check.stdout).contains(expected_code),
            "{name}: check 未报告 {expected_code}"
        );

        let build = hengc()
            .args([
                "build",
                "--out",
                out.to_str().unwrap(),
                src.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&build.stdout);
        let stderr = String::from_utf8_lossy(&build.stderr);
        assert_eq!(
            build.status.code(),
            Some(1),
            "{name}: build 应拒绝错误源码\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            stdout.contains(expected_code),
            "{name}: build 未报告 {expected_code}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            !out.join("Cargo.toml").exists(),
            "{name}: 不应写出 Cargo.toml"
        );
        assert!(!out.join("src/app.rs").exists(), "{name}: 不应写出 app.rs");
        assert!(
            !out.join("target/debug/heng_app").exists(),
            "{name}: 不应产出二进制"
        );
    }
}
