//! 订单服务的 HTTP 端到端测试：真的构建、真的起服务、真的发请求。
//!
//! 场景顺序敏感（库存与订单状态会被前面的请求改变），因此放在一个测试里顺序执行。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 构建订单服务并启动它，返回（子进程, 端口）。
fn start_service() -> (Child, u16) {
    let root = repo_root();
    let out = std::env::temp_dir().join("hengc-orders-e2e");
    let _ = std::fs::remove_dir_all(&out);
    let build = hengc()
        .args([
            "build",
            "--project",
            root.join("demo/orders/heng.toml").to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "构建失败: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let mut child = Command::new(out.join("target/debug/orders"))
        .env("HENG_PORT", "0")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // 服务先打印 `listening on 127.0.0.1:<port>`，据此拿到实际端口。
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let port: u16 = line
        .trim()
        .rsplit(':')
        .next()
        .unwrap()
        .parse()
        .unwrap_or_else(|e| panic!("无法解析端口行 {:?}: {}", line, e));
    (child, port)
}

/// 发一个 HTTP 请求，返回（状态码, 响应体）。
fn request(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.unwrap_or("");
    let raw = format!(
        "{} {} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
        method,
        path,
        body.len(),
        body
    );
    s.write_all(raw.as_bytes()).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let status: u16 = buf
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

#[test]
fn order_service_answers_http_requests() {
    let (mut child, port) = start_service();

    // 1. 查不存在的订单 → 404。
    let (status, body) = request(port, "GET", "/orders/999", None);
    assert_eq!(status, 404, "body: {}", body);
    assert!(body.contains("NotFound"), "body: {}", body);

    // 2. 取消不存在的订单 → 404。
    let (status, body) = request(port, "POST", "/orders/999/cancel", None);
    assert_eq!(status, 404, "body: {}", body);

    // 3. 请求体不是合法 JSON → 400。
    let (status, body) = request(port, "POST", "/orders/1/items", Some("{"));
    assert_eq!(status, 400, "body: {}", body);

    // 4. 请求体缺少参数 → 400。
    let (status, body) = request(port, "POST", "/orders/1/items", Some("{}"));
    assert_eq!(status, 400, "body: {}", body);
    assert!(body.contains("sku_id"), "body: {}", body);

    // 5. qty 违反取值域（Quantity = Int(min: 1)）→ 422。
    let (status, body) = request(
        port,
        "POST",
        "/orders/1/items",
        Some(r#"{"sku_id":"1","qty":0}"#),
    );
    assert_eq!(status, 422, "body: {}", body);

    // 6. 尾斜杠不是同一个路由 → 404。
    let (status, _) = request(port, "GET", "/orders/1/", None);
    assert_eq!(status, 404);

    // 7. 未知路由 → 404。
    let (status, _) = request(port, "GET", "/nope", None);
    assert_eq!(status, 404);

    // 8. 下单成功：域 ID 用字符串传入，返回值是状态名。
    let (status, body) = request(
        port,
        "POST",
        "/orders/1/items",
        Some(r#"{"sku_id":"1","qty":1}"#),
    );
    assert_eq!(status, 200, "body: {}", body);
    assert_eq!(body, "\"Placed\"", "body: {}", body);

    // 9. 查单 → 已下单。
    let (status, body) = request(port, "GET", "/orders/1", None);
    assert_eq!(status, 200, "body: {}", body);
    assert_eq!(body, "\"Placed\"", "body: {}", body);

    // 10. 库存不足（种子数据只有 1 件）→ 409。
    let (status, body) = request(
        port,
        "POST",
        "/orders/1/items",
        Some(r#"{"sku_id":"1","qty":1}"#),
    );
    assert_eq!(status, 409, "body: {}", body);
    assert!(body.contains("OutOfStock"), "body: {}", body);

    // 11. 取消订单 → 已取消。
    let (status, body) = request(port, "POST", "/orders/1/cancel", None);
    assert_eq!(status, 200, "body: {}", body);
    assert_eq!(body, "\"Cancelled\"", "body: {}", body);

    // 12. 重复取消 → 409（非法状态跃迁被 rule 挡住）。
    let (status, body) = request(port, "POST", "/orders/1/cancel", None);
    assert_eq!(status, 409, "body: {}", body);
    assert!(body.contains("AlreadyCancelled"), "body: {}", body);

    let _ = child.kill();
    let _ = child.wait();
}
