use hengc::runtime_http::*;

#[test]
fn parses_flat_json_object() {
    let v = parse_json(r#"{"qty": 3, "name": "x", "ok": true, "none": null}"#).unwrap();
    assert_eq!(v.get("qty").and_then(|j| j.as_i64()), Some(3));
    assert_eq!(v.get("name").and_then(|j| j.as_str()), Some("x"));
    assert_eq!(v.get("ok").and_then(|j| j.as_bool()), Some(true));
    assert_eq!(v.get("none"), Some(&Json::Null));
}

#[test]
fn parses_nested_json() {
    let v = parse_json(r#"{"a": {"b": [1, 2, {"c": "d"}]}}"#).unwrap();
    let arr = v.get("a").and_then(|j| j.get("b")).unwrap();
    assert!(arr.as_obj().is_none());
}

#[test]
fn rejects_trailing_garbage() {
    assert!(parse_json("{} {}").is_err());
    assert!(parse_json("{\"a\":}").is_err());
}

#[test]
fn serializes_id_as_string() {
    assert_eq!(json_to_string(&Json::Str("42".to_string())), "\"42\"");
}

#[test]
fn reads_http_request_with_body() {
    let raw = b"POST /orders?qty=2 HTTP/1.1\r\nHost: x\r\nContent-Length: 13\r\n\r\n{\"qty\": 3}\n";
    let mut buf = raw.as_slice();
    let req = read_request(&mut buf).unwrap().unwrap();
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/orders");
    assert!(req.query.iter().any(|(k, v)| k == "qty" && v == "2"));
    assert_eq!(String::from_utf8_lossy(&req.body), "{\"qty\": 3}\n");
}

#[test]
fn writes_response_with_status_and_body() {
    let mut out = Vec::new();
    write_response(
        &mut out,
        &Response::json(409, "{\"error\":\"x\"}".to_string()),
    )
    .unwrap();
    let s = String::from_utf8(out).unwrap();
    assert!(s.starts_with("HTTP/1.1 409 "));
    assert!(s.contains("Content-Type: application/json"));
    assert!(s.ends_with("{\"error\":\"x\"}"));
}

#[test]
fn error_body_has_stable_shape() {
    let b = error_body("OutOfStock", "库存不足", None);
    let v = parse_json(&b).unwrap();
    assert_eq!(
        v.get("error")
            .and_then(|e| e.get("code"))
            .and_then(|c| c.as_str()),
        Some("OutOfStock")
    );
}

#[test]
fn rejects_oversized_header() {
    let mut raw = Vec::new();
    raw.extend_from_slice(b"GET / HTTP/1.1\r\n");
    // 头部超过 64 KiB。
    for i in 0..2000 {
        raw.extend_from_slice(format!("X-Pad-{}: {}\r\n", i, "y".repeat(64)).as_bytes());
    }
    raw.extend_from_slice(b"\r\n");
    let mut buf = raw.as_slice();
    let err = read_request(&mut buf).unwrap_err();
    assert!(matches!(err, RequestError::HeaderTooLarge), "{:?}", err);
}

#[test]
fn rejects_oversized_body() {
    let raw = format!(
        "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY_BYTES + 1
    );
    let mut buf = raw.as_bytes();
    let err = read_request(&mut buf).unwrap_err();
    assert!(matches!(err, RequestError::BodyTooLarge), "{:?}", err);
}
