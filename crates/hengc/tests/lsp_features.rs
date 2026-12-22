use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;

fn request(id: i64, method: &str, params: serde_json::Value) -> Message {
    Message {
        id: Some(serde_json::json!(id)),
        method: method.to_string(),
        params,
    }
}

const SRC: &str = r#"
type Qty = Int(min: 1);
state OrderStatus { New; Paid; }
schema { Sku { id: Int; } }
rule Reserve(q: Qty) {
  contract { requires(q >= 1); }
  effects { read(db.Sku, by: q); }
  impl @ai { }
}
"#;

const URI: &str = "file:///tmp/lsp_demo.heng";

fn opened_server() -> Server {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &Message {
            id: None,
            method: "textDocument/didOpen".into(),
            params: serde_json::json!({
                "textDocument": {"uri": URI, "text": SRC}
            }),
        },
        &mut out,
    );
    s
}

#[test]
fn completion_offers_keywords_and_symbols() {
    let mut s = opened_server();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &request(
            1,
            "textDocument/completion",
            serde_json::json!({
                "textDocument": {"uri": URI},
                "position": {"line": 9, "character": 0}
            }),
        ),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("rule"), "{}", text);
    assert!(text.contains("Qty"), "{}", text);
    assert!(text.contains("Reserve"), "{}", text);
}

#[test]
fn document_symbol_lists_declarations() {
    let mut s = opened_server();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &request(
            3,
            "textDocument/documentSymbol",
            serde_json::json!({"textDocument": {"uri": URI}}),
        ),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("Reserve"), "{}", text);
    assert!(text.contains("OrderStatus"), "{}", text);
    assert!(text.contains("Qty"), "{}", text);
}

#[test]
fn hover_shows_rule_contract_summary() {
    let mut s = opened_server();
    let mut out: Vec<u8> = Vec::new();
    // 第 5 行（0 起 4）`rule Reserve(q: Qty) {` 里的 Reserve
    s.handle(
        &request(
            4,
            "textDocument/hover",
            serde_json::json!({
                "textDocument": {"uri": URI},
                "position": {"line": 4, "character": 8}
            }),
        ),
        &mut out,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("rule"), "{}", text);
    assert!(text.contains("requires"), "{}", text);
}
