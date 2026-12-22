use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;

fn msg(method: &str, params: serde_json::Value) -> Message {
    Message {
        id: None,
        method: method.to_string(),
        params,
    }
}

#[test]
fn initialize_is_answered() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    let m = Message {
        id: Some(serde_json::json!(1)),
        method: "initialize".into(),
        params: serde_json::json!({}),
    };
    s.handle(&m, &mut out);
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("capabilities"), "{}", text);
}

#[test]
fn unknown_method_returns_error_but_keeps_running() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    let m = Message {
        id: Some(serde_json::json!(9)),
        method: "no/such/method".into(),
        params: serde_json::json!({}),
    };
    let keep = s.handle(&m, &mut out);
    assert!(keep, "未知方法不应让服务器退出");
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("Method not found"), "{}", text);
}

#[test]
fn did_change_publishes_diagnostics() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    let uri = "file:///tmp/x.heng";
    s.handle(
        &msg(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {"uri": uri, "text": "rule A() { impl @ai { db.Sku.set_x(id: id); } }"}
            }),
        ),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("publishDiagnostics"), "{}", text);
    assert!(text.contains("E201"), "{}", text);
}

#[test]
fn exit_stops_the_server() {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    assert!(!s.handle(&msg("exit", serde_json::json!({})), &mut out));
}
