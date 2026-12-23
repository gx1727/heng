use std::path::{Path, PathBuf};
use std::process::Command;

use hengc::diagnostic::Diagnostic;
use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;

fn msg(method: &str, params: serde_json::Value) -> Message {
    Message {
        id: None,
        method: method.to_string(),
        params,
    }
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn init(root: &Path) -> (Server, Vec<u8>) {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &Message {
            id: Some(serde_json::json!(1)),
            method: "initialize".into(),
            params: serde_json::json!({"rootUri": format!("file://{}", root.display())}),
        },
        &mut out,
    );
    (s, out)
}

#[test]
fn missing_import_is_attributed_to_referencing_file() {
    let dir = tmp_dir("hengc-lsp-prog1");
    std::fs::write(dir.join("models.heng"), "pub type Qty = Int(min: 1);\n").unwrap();
    std::fs::write(dir.join("rules.heng"), "rule R(q: Qty) { impl @ai {} }\n").unwrap();
    let (s, _) = init(&dir);
    let diags = s.recheck();
    let rules_path = dir.join("rules.heng");
    assert!(
        diags
            .iter()
            .any(|(p, d)| *p == rules_path && d.code == "E803_MISSING_IMPORT"),
        "{:?}",
        diags
            .iter()
            .map(|(p, d)| (p.clone(), d.code, d.rule.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn impure_function_is_reported_by_lsp() {
    let dir = tmp_dir("hengc-lsp-prog2");
    let text = "function F(): Int { impl { let x = db.Sku.get(1); return 1; } }\n";
    std::fs::write(dir.join("f.heng"), text).unwrap();
    let (s, _) = init(&dir);
    let diags = s.recheck();
    let f_path = dir.join("f.heng");
    assert!(
        diags
            .iter()
            .any(|(p, d)| *p == f_path && d.code == "E701_IMPURE_FUNCTION"),
        "{:?}",
        diags
            .iter()
            .map(|(p, d)| (p.clone(), d.code, d.rule.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn unknown_service_rule_is_reported_by_lsp() {
    let dir = tmp_dir("hengc-lsp-prog3");
    std::fs::write(
        dir.join("s.heng"),
        "service S { route GET /a -> NoSuchRule; }\n",
    )
    .unwrap();
    let (s, _) = init(&dir);
    let diags = s.recheck();
    assert!(
        diags.iter().any(|(_, d)| d.code == "E604_UNKNOWN_RULE"),
        "{:?}",
        diags
            .iter()
            .map(|(p, d)| (p.clone(), d.code, d.rule.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn cli_and_lsp_agree_on_diagnostics() {
    let dir = tmp_dir("hengc-lsp-prog4");
    // 覆盖 E701（不纯 function）、E803（漏 import）、E604（未知 rule）
    std::fs::write(dir.join("models.heng"), "pub type Qty = Int(min: 1);\n").unwrap();
    std::fs::write(dir.join("rules.heng"), "rule R(q: Qty) { impl @ai {} }\n").unwrap();
    std::fs::write(
        dir.join("fns.heng"),
        "function F(): Int { impl { let x = db.Sku.get(1); return 1; } }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("svc.heng"),
        "service S { route GET /a -> NoSuch;\n}\n",
    )
    .unwrap();

    let files: Vec<PathBuf> = ["models.heng", "rules.heng", "fns.heng", "svc.heng"]
        .iter()
        .map(|n| dir.join(n))
        .collect();
    let texts: Vec<(PathBuf, String)> = files
        .iter()
        .map(|p| (p.clone(), std::fs::read_to_string(p).unwrap()))
        .collect();
    let lsp: Vec<Diagnostic> = hengc::checks::check_texts(&texts)
        .into_iter()
        .map(|(_, d)| d)
        .collect();

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .current_dir(&root)
        .args(
            ["check", "--format", "json"]
                .iter()
                .map(|s| s.to_string())
                .chain(files.iter().map(|p| p.to_string_lossy().to_string()))
                .collect::<Vec<_>>(),
        )
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("CLI 输出可解析 JSON");
    let mut cli: Vec<String> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            format!(
                "{}|{}|{}",
                d["code"].as_str().unwrap_or(""),
                d["rule"].as_str().unwrap_or(""),
                d["line"].as_u64().unwrap_or(0)
            )
        })
        .collect();
    let mut lsp_keys: Vec<String> = lsp
        .iter()
        .map(|d| format!("{}|{}|{}", d.code, d.rule, d.line))
        .collect();
    lsp_keys.sort();
    cli.sort();
    assert_eq!(lsp_keys, cli);
}

#[test]
fn did_open_pushes_missing_import_diagnostic() {
    let dir = tmp_dir("hengc-lsp-prog5");
    std::fs::write(dir.join("models.heng"), "pub type Qty = Int(min: 1);\n").unwrap();
    let r_text = "rule R(q: Qty) { impl @ai {} }\n";
    std::fs::write(dir.join("rules.heng"), r_text).unwrap();
    let (mut s, mut out) = init(&dir);
    let uri = format!("file://{}/rules.heng", dir.display());
    s.handle(
        &msg(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {"uri": uri, "text": r_text}
            }),
        ),
        &mut out,
    );
    let pushed = String::from_utf8_lossy(&out);
    assert!(
        pushed.contains("E803_MISSING_IMPORT") && pushed.contains("rules.heng"),
        "{}",
        pushed
    );
}
