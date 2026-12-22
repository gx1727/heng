//! JSON-RPC 2.0 与 LSP 的 `Content-Length` 帧。
//!
//! 手写而不引 LSP crate：依赖白名单保持不变，且我们只需要基础协议。

use std::io::{Read, Write};

use serde_json::{json, Value};

/// 一条消息（请求、通知或响应）。
#[derive(Debug, Clone)]
pub struct Message {
    pub id: Option<Value>,
    pub method: String,
    pub params: Value,
}

/// 读一个帧的原始字节；EOF 或畸形头返回 `None`。
pub fn read_frame(input: &mut impl Read) -> Option<Vec<u8>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = Vec::new();
        loop {
            let mut b = [0u8; 1];
            match input.read(&mut b) {
                Ok(0) => return None,
                Ok(_) => {
                    if b[0] == b'\n' {
                        break;
                    }
                    if b[0] != b'\r' {
                        line.push(b[0]);
                    }
                }
                Err(_) => return None,
            }
        }
        if line.is_empty() {
            break;
        }
        let text = String::from_utf8_lossy(&line).to_string();
        if let Some(v) = text.strip_prefix("Content-Length:") {
            content_length = v.trim().parse::<usize>().ok();
        }
    }
    let len = content_length?;
    let mut body = vec![0u8; len];
    input.read_exact(&mut body).ok()?;
    Some(body)
}

/// 把帧体解析成消息；畸形 JSON 返回 `None`（调用方应跳过并继续）。
pub fn parse_message(body: &[u8]) -> Option<Message> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let method = v
        .get("method")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    let params = v.get("params").cloned().unwrap_or(Value::Null);
    let id = v.get("id").cloned();
    Some(Message { id, method, params })
}

/// 读一条消息。畸形帧返回 `None` —— **调用方无法区分 EOF 与畸形**，
/// 因此服务器主循环应直接用 `read_frame` + `parse_message`。
pub fn read_message(input: &mut impl Read) -> Option<Message> {
    let body = read_frame(input)?;
    parse_message(&body)
}

/// 写一条消息。
pub fn write_message(out: &mut impl Write, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write!(out, "Content-Length: {}\r\n\r\n", body.len())?;
    out.write_all(&body)?;
    out.flush()
}

/// 成功响应。
pub fn response(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// 错误响应。
pub fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// 通知。
pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}
