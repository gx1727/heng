//! HTTP/1.1 + JSON 运行时（自包含，只用 std）。
//!
//! 本模块**既**是 `hengc` crate 的一个模块，**又**被 `include_str!` 原样复制进生成的
//! cargo 项目（`src/runtime_http.rs`）。因此：
//!
//! - 只能用 `std`，不得引用 `crate::` 下任何东西；
//! - 不得依赖 `hengc` 的其它模块；
//! - 生成项目里的业务代码只通过 `Dispatch` trait 与它交互。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

// ---------- 请求与响应 ----------

/// 一个 HTTP 请求（只解析用得到的部分）。
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    /// 不含 query 的路径。
    pub path: String,
    /// query 参数（顺序保留）。
    pub query: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// 取一个 query 参数。
    pub fn query_param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// 一个 HTTP 响应。
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: String,
}

impl Response {
    /// JSON 响应。
    pub fn json(status: u16, body: String) -> Response {
        Response {
            status,
            content_type: "application/json".to_string(),
            body,
        }
    }

    /// 纯文本响应。
    pub fn text(status: u16, body: String) -> Response {
        Response {
            status,
            content_type: "text/plain; charset=utf-8".to_string(),
            body,
        }
    }
}

/// 生成项目的 `app` 实现它，把请求分派到 rule。
pub trait Dispatch {
    fn dispatch(&mut self, req: &Request) -> Response;
}

// ---------- JSON ----------

/// JSON 值（够用即可的最小实现）。
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// 取对象的字段。
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&Vec<(String, Json)>> {
        match self {
            Json::Obj(fields) => Some(fields),
            _ => None,
        }
    }
}

/// JSON 解析的最大嵌套深度。
const MAX_JSON_DEPTH: usize = 64;

/// 解析 JSON 文本（严格子集：解析完不允许有剩余内容）。
pub fn parse_json(s: &str) -> Result<Json, String> {
    let bytes: Vec<char> = s.chars().collect();
    let mut p = JsonParser {
        chars: &bytes,
        pos: 0,
    };
    p.skip_ws();
    let v = p.parse_value(0)?;
    p.skip_ws();
    if p.pos < p.chars.len() {
        return Err(format!(
            "JSON 结束后有多余内容（第 {} 个字符处）",
            p.pos + 1
        ));
    }
    Ok(v)
}

/// 序列化成 JSON 文本。
pub fn json_to_string(v: &Json) -> String {
    let mut out = String::new();
    write_json(&mut out, v);
    out
}

fn write_json(out: &mut String, v: &Json) {
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(n) => out.push_str(&n.to_string()),
        Json::Float(f) => {
            if f.is_finite() {
                out.push_str(&format!("{:?}", f));
            } else {
                out.push_str("null");
            }
        }
        Json::Str(s) => write_json_string(out, s),
        Json::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(out, item);
            }
            out.push(']');
        }
        Json::Obj(fields) => {
            out.push('{');
            for (i, (k, val)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string(out, k);
                out.push(':');
                write_json(out, val);
            }
            out.push('}');
        }
    }
}

/// 写一个 JSON 字符串（含转义）。
fn write_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// JSON 解析器。
struct JsonParser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() {
            match self.chars[self.pos] {
                ' ' | '\t' | '\n' | '\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON 嵌套过深".to_string());
        }
        self.skip_ws();
        match self.peek() {
            None => Err("JSON 内容意外结束".to_string()),
            Some('{') => self.parse_object(depth),
            Some('[') => self.parse_array(depth),
            Some('"') => Ok(Json::Str(self.parse_string()?)),
            Some('t') => self.parse_literal("true", Json::Bool(true)),
            Some('f') => self.parse_literal("false", Json::Bool(false)),
            Some('n') => self.parse_literal("null", Json::Null),
            Some(c) if c == '-' || c.is_ascii_digit() => self.parse_number(),
            Some(c) => Err(format!("JSON 里出现非法字符 '{}'", c)),
        }
    }

    fn parse_literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        for expected in word.chars() {
            if self.peek() != Some(expected) {
                return Err(format!("JSON 期望字面量 '{}'", word));
            }
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_object(&mut self, depth: usize) -> Result<Json, String> {
        self.pos += 1; // `{`
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(':') {
                return Err("JSON 对象缺少 ':'".to_string());
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some('}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(fields));
                }
                _ => return Err("JSON 对象缺少 ',' 或 '}'".to_string()),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Json, String> {
        self.pos += 1; // `[`
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            let value = self.parse_value(depth + 1)?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some(']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err("JSON 数组缺少 ',' 或 ']'".to_string()),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some('"') {
            return Err("JSON 期望字符串".to_string());
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let c = match self.peek() {
                Some(c) => c,
                None => return Err("JSON 字符串没有闭合".to_string()),
            };
            self.pos += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let esc = match self.peek() {
                        Some(e) => e,
                        None => return Err("JSON 转义不完整".to_string()),
                    };
                    self.pos += 1;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let mut code = 0u32;
                            for _ in 0..4 {
                                let h = match self.peek() {
                                    Some(h) => h,
                                    None => return Err("JSON \\u 转义不完整".to_string()),
                                };
                                self.pos += 1;
                                let digit = h
                                    .to_digit(16)
                                    .ok_or_else(|| "JSON \\u 转义含非法字符".to_string())?;
                                code = code * 16 + digit;
                            }
                            match char::from_u32(code) {
                                Some(ch) => out.push(ch),
                                None => return Err("JSON \\u 转义不是合法字符".to_string()),
                            }
                        }
                        other => return Err(format!("JSON 不支持的转义 '\\{}'", other)),
                    }
                }
                c => out.push(c),
            }
        }
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
        }
        let mut is_float = false;
        if self.peek() == Some('.') {
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        if text.is_empty() || text == "-" {
            return Err("JSON 数字不合法".to_string());
        }
        if is_float {
            text.parse::<f64>()
                .map(Json::Float)
                .map_err(|_| "JSON 数字不合法".to_string())
        } else {
            match text.parse::<i64>() {
                Ok(n) => Ok(Json::Int(n)),
                Err(_) => text
                    .parse::<f64>()
                    .map(Json::Float)
                    .map_err(|_| "JSON 数字不合法".to_string()),
            }
        }
    }
}

// ---------- HTTP ----------

/// 统一错误响应体：`{"error":{"code":..,"message":..}}`。
pub fn error_body(code: &str, message: &str, context: Option<&str>) -> String {
    let mut err = vec![
        ("code".to_string(), Json::Str(code.to_string())),
        ("message".to_string(), Json::Str(message.to_string())),
    ];
    if let Some(ctx) = context {
        err.push(("context".to_string(), Json::Str(ctx.to_string())));
    }
    json_to_string(&Json::Obj(vec![("error".to_string(), Json::Obj(err))]))
}

/// 头部（含请求行与响应头）的最大字节数。
pub const MAX_HEADER_BYTES: usize = 64 * 1024;

/// 请求体的最大字节数。
pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// 读请求时的错误。
#[derive(Debug)]
pub enum RequestError {
    /// 底层 IO 错误。
    Io(std::io::Error),
    /// 头部过大。
    HeaderTooLarge,
    /// 请求体过大。
    BodyTooLarge,
}

impl From<std::io::Error> for RequestError {
    fn from(e: std::io::Error) -> RequestError {
        RequestError::Io(e)
    }
}

/// 读一个 HTTP 请求；返回 `None` 表示对端关闭了连接。
pub fn read_request(stream: &mut impl Read) -> Result<Option<Request>, RequestError> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        if let Some(pos) = find(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(RequestError::HeaderTooLarge);
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }

    if content_length > MAX_BODY_BYTES {
        return Err(RequestError::BodyTooLarge);
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (target.clone(), Vec::new()),
    };
    Ok(Some(Request {
        method,
        path,
        query,
        body,
    }))
}

/// 写一个 HTTP 响应。
pub fn write_response(w: &mut impl Write, resp: &Response) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp.status,
        reason_phrase(resp.status),
        resp.content_type,
        resp.body.len()
    );
    w.write_all(head.as_bytes())?;
    w.write_all(resp.body.as_bytes())?;
    w.flush()
}

/// 状态码对应的短语。
pub fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

/// 解析 query 串（`k=v&k2=v2`），值做百分号解码。
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in q.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = match part.split_once('=') {
            Some((k, v)) => (k, v),
            None => (part, ""),
        };
        out.push((percent_decode(k), percent_decode(v)));
    }
    out
}

/// 百分号解码（`%XX` → 字节，UTF-8 lossy）。
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 在字节串里找子串。
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// 绑定监听端口（`port = 0` 表示由系统分配）。
pub fn bind(host: &str, port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind((host, port))
}

/// 在已有监听器上启动服务（每连接一线程）。
pub fn serve_listener<D: Dispatch + Send + 'static>(
    app: D,
    listener: TcpListener,
) -> std::io::Result<()> {
    let shared = Arc::new(Mutex::new(app));
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(_) => continue,
        };
        let shared = Arc::clone(&shared);
        let _ = std::thread::spawn(move || {
            handle_connection(shared, stream);
        });
    }
    Ok(())
}

/// 绑定并启动服务。
pub fn serve<D: Dispatch + Send + 'static>(app: D, host: &str, port: u16) -> std::io::Result<()> {
    let listener = bind(host, port)?;
    serve_listener(app, listener)
}

/// 处理一个连接：读请求 → 分派 → 写响应。
fn handle_connection<D: Dispatch>(shared: Arc<Mutex<D>>, mut stream: TcpStream) {
    // 读超时：避免慢连接长期占住线程。
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let request = match read_request(&mut stream) {
        Ok(Some(r)) => r,
        Err(RequestError::HeaderTooLarge) => {
            let _ = write_response(
                &mut stream,
                &Response::json(431, error_body("HeaderTooLarge", "请求头过大", None)),
            );
            return;
        }
        Err(RequestError::BodyTooLarge) => {
            let _ = write_response(
                &mut stream,
                &Response::json(413, error_body("BodyTooLarge", "请求体过大", None)),
            );
            return;
        }
        _ => return,
    };
    let response = {
        let mut guard = match shared.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.dispatch(&request)
    };
    let _ = write_response(&mut stream, &response);
}

/// 把 query 串转成 `HashMap`（同名参数取最后一个）。
pub fn query_map(req: &Request) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v) in &req.query {
        map.insert(k.clone(), v.clone());
    }
    map
}
