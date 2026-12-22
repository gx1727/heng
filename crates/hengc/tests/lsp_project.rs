use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;

fn msg(method: &str, params: serde_json::Value) -> Message {
    Message {
        id: None,
        method: method.to_string(),
        params,
    }
}

fn init_server(root: &std::path::Path) -> (Server, Vec<u8>) {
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
fn project_index_sees_other_files() {
    let dir = std::env::temp_dir().join("hengc-lsp-proj");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // b.heng 声明状态 S；a.heng 跃迁到 S.Nope（不存在）→ 跨文件 E101
    std::fs::write(
        dir.join("b.heng"),
        "state S { A; B; transitions { A -> B; } }\n",
    )
    .unwrap();
    let a_text = "rule R() { impl @ai { transition(cur, S.Nope, expected_version: v); } }\n";
    std::fs::write(dir.join("a.heng"), a_text).unwrap();

    let (mut s, mut out) = init_server(&dir);
    s.handle(
        &msg(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {"uri": format!("file://{}/a.heng", dir.display()), "text": a_text}
            }),
        ),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("E101"), "项目索引应报出跨文件 E101: {}", text);
}

#[test]
fn project_index_reports_unknown_type_across_files() {
    let dir = std::env::temp_dir().join("hengc-lsp-proj2");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.heng"), "type Qty = Int(min: 1);\n").unwrap();
    let r_text = "rule R(q: MissingType) { impl @ai {} }\n";
    std::fs::write(dir.join("r.heng"), r_text).unwrap();

    let (mut s, mut out) = init_server(&dir);
    s.handle(
        &msg(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {"uri": format!("file://{}/r.heng", dir.display()), "text": r_text}
            }),
        ),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("E503"), "应报出跨文件 E503: {}", text);
}

#[test]
fn diagnostics_match_cli_for_project() {
    let dir = std::env::temp_dir().join("hengc-lsp-proj3");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a =
        "type Qty = Int(min: 1);\nrule R(q: Qty) { contract { requires(q >= 1); } impl @ai {} }\n";
    std::fs::write(dir.join("a.heng"), a).unwrap();

    let (s, _) = init_server(&dir);
    let lsp_diags = s.recheck();
    // CLI 路径
    let args = vec![dir.join("a.heng")];
    let cli_diags = hengc::checks::check_files(&args, None);
    let mut a_keys: Vec<String> = lsp_diags
        .iter()
        .map(|(_, d)| format!("{}|{}|{}", d.code, d.line, d.rule))
        .collect();
    let mut b_keys: Vec<String> = cli_diags
        .iter()
        .map(|d| format!("{}|{}|{}", d.code, d.line, d.rule))
        .collect();
    a_keys.sort();
    b_keys.sort();
    assert_eq!(a_keys, b_keys);
}
