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

#[test]
fn transaction_backend_failures_are_not_silent() {
    let dir = std::env::temp_dir().join("hengc-behavior-transaction-failures");
    build_source(
        &dir,
        r#"
type SkuId = Id<Sku>;
schema { Sku { id: SkuId; qty: Int; } }
enum E { Boom; }

rule Success(sku_id: SkuId): Result<Int, E> {
  effects { write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.insert(id: sku_id, qty: 7) or raise E.Boom;
    } on_abort(e) { return Err(e); }
  }
}

rule Failure(sku_id: SkuId): Result<Int, E> {
  effects { write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.insert(id: sku_id, qty: 7) or raise E.Boom;
      raise E.Boom;
    } on_abort(e) { return Err(e); }
  }
}
"#,
    );

    let out = dir.join("out");
    let tests_dir = out.join("tests");
    std::fs::create_dir_all(&tests_dir).unwrap();
    std::fs::write(
        tests_dir.join("transaction_failures.rs"),
        GENERATED_TRANSACTION_FAILURE_TESTS,
    )
    .unwrap();
    let output = Command::new("cargo")
        .args([
            "test",
            "--manifest-path",
            out.join("Cargo.toml").to_str().unwrap(),
            "--test",
            "transaction_failures",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "事务后端故障测试失败:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let generated = std::fs::read_to_string(out.join("src/app.rs")).unwrap();
    assert!(
        !generated.contains("let _ = app.backend.lock().unwrap().commit();"),
        "seed 不得忽略 commit 结果"
    );
}

fn run_binary(bin: &Path) -> std::process::Output {
    Command::new(bin).output().unwrap()
}

/// F05/F10 骨架：成功路径写入 `qty = 1`，契约声称 after 值等于 `expected_qty`。
fn success_ensures_source(expected_qty: &str) -> String {
    format!(
        r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema {{ Sku {{ id: SkuId; qty: Qty; version: Int; }} }}
enum E {{ Boom; }}

rule Check(sku_id: SkuId): Result<Int, E> {{
  context {{ sku_before = db.Sku.get(sku_id); }}
  contract {{
    checks {{ sku_before.is_some(); }}
    ensures(result.is_ok() implies sku_after.qty == {expected_qty});
  }}
  effects {{ read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }}
  impl @ai {{
    db.Sku.set_qty(id: sku_id, qty: 1);
    return Ok(0);
  }}
}}
"#
    )
}

/// F05：成功路径写后状态与契约不符 → 成功分支 ensures 必须失败，且带契约上下文。
#[test]
fn success_ensures_detects_wrong_written_state() {
    let dir = std::env::temp_dir().join("hengc-behavior-success-ensures");
    let bin = build_source(&dir, &success_ensures_source("999"));
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "写后状态违反成功契约时必须失败\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("ensures violated"),
        "失败信号必须是 ensures 断言而不是任意 panic\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("sku_after.qty == 999"),
        "诊断应包含具体契约文本\nstdout: {stdout}\nstderr: {stderr}"
    );
}

/// F10（兼 F05 合法控制）：合法实现检查、构建、运行契约断言全部通过。
#[test]
fn valid_implementation_passes_check_build_and_contract_assertions() {
    let dir = std::env::temp_dir().join("hengc-behavior-valid-control");
    let src = success_ensures_source("1");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, &src).unwrap();

    let check = hengc()
        .args(["check", f.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        check.status.code(),
        Some(0),
        "合法实现 check 必须通过\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    let bin = build_source(&dir, &src);
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "合法实现运行契约断言不得误报\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("Ok("),
        "合法实现应返回业务成功\nstdout: {stdout}"
    );
}

/// 失败分支 `ensures` 的公共源码骨架（状态保持：`sku_after.qty == sku_before.qty`）。
fn error_ensures_source(impl_body: &str) -> String {
    format!(
        r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema {{ Sku {{ id: SkuId; qty: Qty; version: Int; }} }}
enum E {{ Boom; }}

rule Check(sku_id: SkuId, qty: Qty): Result<Int, E> {{
  context {{ sku_before = db.Sku.get(sku_id); }}
  contract {{
    checks {{ sku_before.is_some(); }}
    ensures(result.is_err() implies sku_after.qty == sku_before.qty);
  }}
  effects {{ read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }}
  impl @ai {{
{impl_body}
  }}
}}
"#,
        impl_body = impl_body
    )
}

#[test]
fn early_error_return_enforces_error_ensures() {
    let dir = std::env::temp_dir().join("hengc-behavior-early-error");
    let bin = build_source(
        &dir,
        &error_ensures_source("    db.Sku.set_qty(id: sku_id, qty: 999);\n    return Err(E.Boom);"),
    );
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "提前 Err 破坏了状态保持，错误分支 ensures 必须失败\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("ensures violated"),
        "缺少 ensures 诊断\nstdout: {stdout}\nstderr: {stderr}"
    );
}

#[test]
fn error_ensures_pass_when_state_preserved() {
    let dir = std::env::temp_dir().join("hengc-behavior-error-preserved");
    let bin = build_source(
        &dir,
        &error_ensures_source("    db.Sku.set_qty(id: sku_id, qty: 1);\n    return Err(E.Boom);"),
    );
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "状态保持正确时不应误报\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("Err("), "应返回业务错误\nstdout: {stdout}");
}

#[test]
fn transaction_raise_enforces_error_ensures_after_rollback() {
    // 回滚后状态保持 → 通过。
    let dir = std::env::temp_dir().join("hengc-behavior-tx-error-ok");
    let bin = build_source(
        &dir,
        &error_ensures_source(
            "    transaction {\n      db.Sku.set_qty(id: sku_id, qty: 999);\n      raise E.Boom;\n    } on_abort(e) { return Err(e); }",
        ),
    );
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "回滚后状态已保持，不应报错\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("Err("), "应返回业务错误\nstdout: {stdout}");

    // on_abort 篡改状态 → 错误分支 ensures 必须失败。
    let dir = std::env::temp_dir().join("hengc-behavior-tx-error-tampered");
    let bin = build_source(
        &dir,
        &error_ensures_source(
            "    transaction {\n      db.Sku.set_qty(id: sku_id, qty: 999);\n      raise E.Boom;\n    } on_abort(e) {\n      db.Sku.set_qty(id: sku_id, qty: 42);\n      return Err(e);\n    }",
        ),
    );
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "on_abort 篡改状态后错误分支 ensures 必须失败\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("ensures violated"),
        "缺少 ensures 诊断\nstdout: {stdout}\nstderr: {stderr}"
    );
}

#[test]
fn function_error_return_enforces_error_ensures() {
    let dir = std::env::temp_dir().join("hengc-behavior-function-error");
    let bin = build_source(
        &dir,
        r#"
enum E { Bad; }

function Guard(n: Int): Result<Int, E> {
  contract { ensures(result.is_err() implies n == 0); }
  impl {
    if (n > 0) {
      return Err(E.Bad);
    }
    return Ok(n);
  }
}

rule Trigger(): Result<Int, E> {
  impl {
    let r = Guard(5);
    return r;
  }
}
"#,
    );
    let out = run_binary(&bin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "function 提前 Err 不能绕过错误分支 ensures\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("ensures violated"),
        "缺少 ensures 诊断\nstdout: {stdout}\nstderr: {stderr}"
    );
}

const GENERATED_TRANSACTION_FAILURE_TESTS: &str = r#"
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use heng_app::app::{failure, success, App, E, FailureCtx, SkuId, SuccessCtx};
use heng_app::runtime::{Backend, DbError, MemoryBackend, Value};
use heng_app::app::schema;

#[derive(Clone, Copy)]
enum FailAt {
    Begin,
    Commit,
    Rollback,
}

#[derive(Clone, Copy)]
enum RuleKind {
    Success,
    Failure,
}

type Events = Arc<Mutex<Vec<&'static str>>>;

struct FaultBackend {
    inner: MemoryBackend,
    fail_at: FailAt,
    events: Events,
}

impl FaultBackend {
    fn failed(&self, stage: &'static str) -> DbError {
        DbError::Backend(format!("injected {} failure", stage))
    }
}

impl Backend for FaultBackend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError> {
        self.inner.get(table, key)
    }

    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError> {
        self.events.lock().unwrap().push("insert");
        self.inner.insert(table, key, values)
    }

    fn update(
        &self,
        table: &str,
        key: i64,
        expected_version: Option<i64>,
        values: Vec<Value>,
    ) -> Result<(), DbError> {
        self.inner.update(table, key, expected_version, values)
    }

    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError> {
        self.inner.rows(table)
    }

    fn begin(&self) -> Result<(), DbError> {
        self.events.lock().unwrap().push("begin");
        if matches!(self.fail_at, FailAt::Begin) {
            return Err(self.failed("begin"));
        }
        self.inner.begin()
    }

    fn commit(&self) -> Result<(), DbError> {
        self.events.lock().unwrap().push("commit");
        if matches!(self.fail_at, FailAt::Commit) {
            return Err(self.failed("commit"));
        }
        self.inner.commit()
    }

    fn rollback(&self) -> Result<(), DbError> {
        self.events.lock().unwrap().push("rollback");
        if matches!(self.fail_at, FailAt::Rollback) {
            return Err(self.failed("rollback"));
        }
        self.inner.rollback()
    }
}

fn invoke(fail_at: FailAt, rule: RuleKind) -> (std::thread::Result<Result<i64, E>>, Events) {
    let events = Events::default();
    let backend: Arc<Mutex<dyn Backend>> = Arc::new(Mutex::new(FaultBackend {
        inner: MemoryBackend::new(schema()),
        fail_at,
        events: Arc::clone(&events),
    }));
    let mut app = App::new(backend);
    let result = catch_unwind(AssertUnwindSafe(|| match rule {
        RuleKind::Success => {
            let mut ctx = SuccessCtx::new(&mut app);
            success(&mut ctx, SkuId::new(1))
        }
        RuleKind::Failure => {
            let mut ctx = FailureCtx::new(&mut app);
            failure(&mut ctx, SkuId::new(1))
        }
    }));
    (result, events)
}

fn panic_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<String>() {
        return text.clone();
    }
    if let Some(text) = payload.downcast_ref::<&str>() {
        return (*text).to_string();
    }
    "unknown panic payload".to_string()
}

#[test]
fn begin_failure_stops_body_and_commit() {
    let (result, events) = invoke(FailAt::Begin, RuleKind::Success);
    let payload = result.err().expect("begin 故障不得返回业务成功");
    let message = panic_text(payload.as_ref());
    assert!(message.contains("Success"), "缺少 rule 上下文: {}", message);
    assert!(message.contains("begin"), "缺少 begin 阶段: {}", message);
    assert!(message.contains("injected begin failure"), "丢失后端错误: {}", message);
    assert_eq!(events.lock().unwrap().as_slice(), &["begin"]);
}

#[test]
fn commit_failure_is_visible_with_rule_and_backend_error() {
    let (result, events) = invoke(FailAt::Commit, RuleKind::Success);
    let payload = result.err().expect("commit 故障不得返回业务成功");
    let message = panic_text(payload.as_ref());
    assert!(message.contains("Success"), "缺少 rule 上下文: {}", message);
    assert!(message.contains("commit"), "缺少 commit 阶段: {}", message);
    assert!(message.contains("injected commit failure"), "丢失后端错误: {}", message);
    assert_eq!(events.lock().unwrap().as_slice(), &["begin", "insert", "commit"]);
}

#[test]
fn rollback_failure_preserves_business_and_backend_errors() {
    let (result, events) = invoke(FailAt::Rollback, RuleKind::Failure);
    let payload = result.err().expect("rollback 故障不得静默丢失");
    let message = panic_text(payload.as_ref());
    assert!(message.contains("Failure"), "缺少 rule 上下文: {}", message);
    assert!(message.contains("Boom"), "丢失原业务错误: {}", message);
    assert!(message.contains("rollback"), "缺少 rollback 阶段: {}", message);
    assert!(message.contains("injected rollback failure"), "丢失后端错误: {}", message);
    assert_eq!(events.lock().unwrap().as_slice(), &["begin", "insert", "rollback"]);
}
"#;
