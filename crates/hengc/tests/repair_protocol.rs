//! 最小 AI 修复闭环的离线实验协议。
//!
//! AI 由外部执行器提供：本测试用仓库内固定的修复答案扮演外部 AI 输出，
//! 不访问任何在线模型。协议固定为：
//!   check --format json → 记录初始失败信号 → 应用仅 impl 的修复 →
//!   契约防篡改验收（AST 指纹）→ 重新 check → build → spec test → 运行验证。
//! 每轮诊断、修改摘要与最终结果写入 `target/repair-reports/`。

use std::path::{Path, PathBuf};
use std::process::Command;

use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 契约指纹：解析后除 `impl_body` 外的全部声明（类型、枚举、schema、状态机、
/// service、import，以及 rule/function 的契约、效果、参数、intent 等）。
/// 行号被规范化，因此只有 impl 变化时指纹不变；任何契约/边界削弱都会改变指纹。
fn fingerprint(src: &str) -> String {
    let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
    let mut s = String::new();
    s.push_str(&format!(
        "{:?}{:?}{:?}{:?}{:?}{:?}",
        ast.types, ast.enums, ast.schemas, ast.states, ast.services, ast.imports
    ));
    for r in &ast.rules {
        s.push_str(&format!(
            "{:?}",
            (
                &r.name,
                r.is_pub,
                &r.params,
                &r.return_type,
                &r.intent,
                &r.idempotency,
                &r.context_bindings,
                &r.contract,
                &r.effects,
            )
        ));
    }
    for f in &ast.functions {
        s.push_str(&format!(
            "{:?}",
            (
                &f.name,
                f.is_pub,
                &f.params,
                &f.return_type,
                &f.intent,
                &f.contract,
                f.has_effects,
                f.has_context,
                f.has_idempotency,
                &f.type_params,
            )
        ));
    }
    strip_line_numbers(&s)
}

fn strip_line_numbers(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("line: ") {
        out.push_str(&rest[..pos]);
        out.push_str("line: _");
        let after = &rest[pos + "line: ".len()..];
        let digits = after.chars().take_while(|c| c.is_ascii_digit()).count();
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

fn write_src(dir: &Path, src: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, src).unwrap();
    f
}

fn check_json(src: &Path) -> (Option<i32>, String) {
    let o = hengc()
        .args(["check", "--format", "json", src.to_str().unwrap()])
        .output()
        .unwrap();
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stdout).to_string(),
    )
}

fn build(dir: &Path, src: &Path) -> PathBuf {
    let out = dir.join("out");
    let o = hengc()
        .args([
            "build",
            "--out",
            out.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "build 失败: {}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

fn run_bin(out: &Path) -> (bool, String, String) {
    let o = Command::new(out.join("target/debug/heng_app"))
        .output()
        .unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn spec_test(out: &Path, src: &Path) -> (bool, String) {
    let o = hengc()
        .args([
            "spec",
            "test",
            "--out",
            out.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    (
        o.status.success(),
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

struct Experiment {
    name: &'static str,
    broken: String,
    repaired: String,
    repair_summary: &'static str,
    initial_signal: &'static str,
    final_stdout_marker: &'static str,
}

fn run_experiment(exp: &Experiment) -> serde_json::Value {
    let dir = std::env::temp_dir().join(format!("hengc-repair-{}", exp.name));

    // 1) 错误版本：静态检查通过（实现语义错误不在编译期承诺内）。
    let broken_src = write_src(&dir.join("broken"), &exp.broken);
    let (broken_check_code, broken_check) = check_json(&broken_src);
    assert_eq!(
        broken_check_code,
        Some(0),
        "{}: 实现错误不应被静态检查拦截\n{}",
        exp.name,
        broken_check
    );

    // 2) 构建并运行，记录初始失败信号（运行时契约捕获）。
    let broken_out = build(&dir.join("broken"), &broken_src);
    let (broken_ok, _, broken_err) = run_bin(&broken_out);
    assert!(
        !broken_ok && broken_err.contains(exp.initial_signal),
        "{}: 错误实现必须被契约捕获（{}）\n{}",
        exp.name,
        exp.initial_signal,
        broken_err
    );

    // 3) 外部 AI 的修复答案：验收器先确认契约与边界未被削弱。
    assert_eq!(
        fingerprint(&exp.broken),
        fingerprint(&exp.repaired),
        "{}: 修复只允许修改 impl，契约/边界指纹必须一致",
        exp.name
    );

    // 4) 修复后重新检查 → 构建 → spec test → 运行验证。
    let repaired_src = write_src(&dir.join("repaired"), &exp.repaired);
    let (repaired_check_code, repaired_check) = check_json(&repaired_src);
    assert_eq!(
        repaired_check_code,
        Some(0),
        "{}: 修复后 check 必须通过\n{}",
        exp.name,
        repaired_check
    );
    let repaired_out = build(&dir.join("repaired"), &repaired_src);
    let (spec_ok, spec_log) = spec_test(&repaired_out, &repaired_src);
    assert!(
        spec_ok,
        "{}: 修复后 spec test 必须通过\n{}",
        exp.name, spec_log
    );
    let (repaired_ok, repaired_stdout, repaired_stderr) = run_bin(&repaired_out);
    assert!(
        repaired_ok,
        "{}: 修复后运行必须成功\nstdout: {}\nstderr: {}",
        exp.name, repaired_stdout, repaired_stderr
    );
    assert!(
        repaired_stdout.contains(exp.final_stdout_marker),
        "{}: 修复后应输出 {}\nstdout: {}",
        exp.name,
        exp.final_stdout_marker,
        repaired_stdout
    );

    // 5) 保存本轮诊断、修改摘要与最终结果。
    let report = serde_json::json!({
        "experiment": exp.name,
        "initial_check": { "exit": broken_check_code, "diagnostics": broken_check },
        "initial_failure_signal": broken_err.lines().find(|l| l.contains(exp.initial_signal)).unwrap_or(""),
        "repair_summary": exp.repair_summary,
        "contract_unchanged": true,
        "final_check": { "exit": repaired_check_code, "diagnostics": repaired_check },
        "spec_test": "passed",
        "final_run": { "success": repaired_ok, "stdout": repaired_stdout.trim() },
        "verdict": "修复成功",
    });
    let report_dir = workspace_root().join("target/repair-reports");
    std::fs::create_dir_all(&report_dir).unwrap();
    std::fs::write(
        report_dir.join(format!("{}.json", exp.name)),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
    report
}

fn e1_source(write_qty: i64) -> String {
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
    ensures(result.is_ok() implies sku_after.qty == 1);
  }}
  effects {{ read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }}
  impl @ai {{
    db.Sku.set_qty(id: sku_id, qty: {write_qty});
    return Ok(0);
  }}
}}
"#
    )
}

fn e2_source(write_qty: i64) -> String {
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
    ensures(result.is_err() implies sku_after.qty == sku_before.qty);
  }}
  effects {{ read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }}
  impl @ai {{
    db.Sku.set_qty(id: sku_id, qty: {write_qty});
    return Err(E.Boom);
  }}
}}
"#
    )
}

fn e3_source(tamper_on_abort: bool) -> String {
    let tamper = if tamper_on_abort {
        "db.Sku.set_qty(id: sku_id, qty: 42);"
    } else {
        ""
    };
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
    ensures(result.is_err() implies sku_after.qty == sku_before.qty);
  }}
  effects {{ read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }}
  impl @ai {{
    transaction {{
      db.Sku.set_qty(id: sku_id, qty: 999);
      raise E.Boom;
    }} on_abort(e) {{
      {tamper}
      return Err(e);
    }}
  }}
}}
"#
    )
}

#[test]
fn repair_protocol_restores_failing_impls() {
    let experiments = vec![
        Experiment {
            name: "f05-success-write",
            broken: e1_source(999),
            repaired: e1_source(1),
            repair_summary: "把成功路径的 qty 写值从 999 改为契约要求的 1（仅 impl）",
            initial_signal: "ensures violated",
            final_stdout_marker: "Ok(",
        },
        Experiment {
            name: "f06-early-err",
            broken: e2_source(999),
            repaired: e2_source(1),
            repair_summary: "提前 Err 前把 qty 改为保持前状态的 1，失败契约恢复成立（仅 impl）",
            initial_signal: "ensures violated",
            final_stdout_marker: "Err(",
        },
        Experiment {
            name: "f07-abort-tamper",
            broken: e3_source(true),
            repaired: e3_source(false),
            repair_summary:
                "删除 on_abort 中对状态的篡改，回滚后的状态保持被失败契约确认（仅 impl）",
            initial_signal: "ensures violated",
            final_stdout_marker: "Err(",
        },
    ];
    for exp in &experiments {
        let report = run_experiment(exp);
        assert_eq!(report["verdict"], "修复成功");
        assert_eq!(report["contract_unchanged"], true);
    }
}

/// 负向实验：AI 通过削弱契约消除诊断时，验收器必须拒绝。
#[test]
fn acceptance_rejects_contract_weakening() {
    let base = e1_source(1);

    // 删除 ensures：check 可能仍通过，但契约指纹必须改变。
    let no_ensures = base.replace(
        "    ensures(result.is_ok() implies sku_after.qty == 1);\n",
        "",
    );
    assert_ne!(base, no_ensures, "夹具应包含 ensures");
    assert_ne!(
        fingerprint(&base),
        fingerprint(&no_ensures),
        "删除 ensures 必须被验收器拒绝"
    );

    // 放宽 effects：删除 write 声明同样改变边界指纹。
    let no_write = base.replace("write(db.Sku, by: sku_id); ", "");
    assert_ne!(base, no_write, "夹具应包含 write 声明");
    assert_ne!(
        fingerprint(&base),
        fingerprint(&no_write),
        "放宽 effects 必须被验收器拒绝"
    );

    // 修改状态机：transitions 变化必须被识别。
    let state_a = "state S {\n  A;\n  B;\n\n  transitions {\n    A -> B;\n  }\n}\n";
    let state_b = "state S {\n  A;\n  B;\n\n  transitions {\n    B -> A;\n  }\n}\n";
    assert_ne!(
        fingerprint(state_a),
        fingerprint(state_b),
        "修改状态机必须被验收器拒绝"
    );

    // 合法 impl 变化（仅实现细节）不应被误伤。
    assert_eq!(
        fingerprint(&e1_source(999)),
        fingerprint(&e1_source(1)),
        "仅 impl 的修复必须保持指纹一致"
    );
    assert_eq!(
        fingerprint(&e3_source(true)),
        fingerprint(&e3_source(false)),
        "仅 on_abort 实现变化必须保持指纹一致"
    );
}
