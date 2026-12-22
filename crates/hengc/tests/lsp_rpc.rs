use std::io::Cursor;

use hengc::lsp::rpc::{error_response, read_message, response, write_message};

fn frame(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
}

#[test]
fn reads_a_message() {
    let mut input = Cursor::new(frame(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    ));
    let m = read_message(&mut input).expect("应读到消息");
    assert_eq!(m.method, "initialize");
    assert_eq!(m.id, Some(serde_json::json!(1)));
}

#[test]
fn malformed_json_does_not_panic() {
    let mut input = Cursor::new(frame("{ 不是 JSON"));
    assert!(read_message(&mut input).is_none());
}

#[test]
fn eof_returns_none() {
    let mut input = Cursor::new(Vec::new());
    assert!(read_message(&mut input).is_none());
}

#[test]
fn write_then_read_roundtrip() {
    let mut out: Vec<u8> = Vec::new();
    write_message(
        &mut out,
        &response(serde_json::json!(7), serde_json::json!({"ok": true})),
    )
    .unwrap();
    let mut input = Cursor::new(out);
    let m = read_message(&mut input).expect("应读到消息");
    assert_eq!(m.id, Some(serde_json::json!(7)));
}

#[test]
fn error_response_has_error_field() {
    let e = error_response(serde_json::json!(1), -32601, "Method not found");
    assert_eq!(e["error"]["code"], serde_json::json!(-32601));
    assert_eq!(e["error"]["message"], serde_json::json!("Method not found"));
}
