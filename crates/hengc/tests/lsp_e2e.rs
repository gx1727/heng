use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

fn send(stdin: &mut std::process::ChildStdin, body: &str) {
    write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
    stdin.flush().unwrap();
}

fn read_frame(stdout: &mut BufReader<std::process::ChildStdout>) -> String {
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0u8; len];
    stdout.read_exact(&mut body).unwrap();
    String::from_utf8_lossy(&body).to_string()
}

#[test]
fn lsp_command_answers_initialize_and_exits() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    );
    let text = read_frame(&mut stdout);
    assert!(text.contains("capabilities"), "{}", text);

    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"exit"}"#);
    drop(stdin);
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn lsp_command_publishes_diagnostics_on_open() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///tmp/e2e.heng","text":"rule A() { impl @ai { db.Sku.set_x(id: id); } }"}}}"#,
    );
    let text = read_frame(&mut stdout);
    assert!(text.contains("publishDiagnostics"), "{}", text);
    assert!(text.contains("E201"), "{}", text);

    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"exit"}"#);
    drop(stdin);
    let _ = child.wait();
}

#[test]
fn malformed_frame_does_not_kill_the_server() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    // 先发一帧畸形 JSON
    send(&mut stdin, "{ 这不是 JSON");
    // 服务器必须还活着并响应后续请求
    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    );
    let text = read_frame(&mut stdout);
    assert!(text.contains("capabilities"), "{}", text);

    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"exit"}"#);
    drop(stdin);
    assert_eq!(child.wait().unwrap().code(), Some(0));
}
