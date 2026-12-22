//! LSP 项目索引的端到端测试：改 A 文件导致 B 文件的跨文件错误被推送。

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

struct Client {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Client {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hengc"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Client {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, body: &str) {
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.stdin.flush().unwrap();
    }

    /// 读一帧的 JSON 文本。
    fn read(&mut self) -> String {
        let mut len = 0usize;
        loop {
            let mut line = String::new();
            self.stdout.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(v) = line.strip_prefix("Content-Length:") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut body = vec![0u8; len];
        self.stdout.read_exact(&mut body).unwrap();
        String::from_utf8_lossy(&body).to_string()
    }

    fn finish(mut self) {
        self.send(r#"{"jsonrpc":"2.0","method":"exit"}"#);
        drop(self.stdin);
        let _ = self.child.wait();
    }
}

#[test]
fn editing_one_file_pushes_other_documents_diagnostics() {
    let dir = std::env::temp_dir().join("hengc-lsp-proj-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // a.heng 声明 Qty；b.heng 用到 Qty
    std::fs::write(dir.join("a.heng"), "type Qty = Int(min: 1);\n").unwrap();
    let b_text = "rule R(q: Qty) { impl @ai {} }\n";
    std::fs::write(dir.join("b.heng"), b_text).unwrap();
    let uri_a = format!("file://{}/a.heng", dir.display());
    let uri_b = format!("file://{}/b.heng", dir.display());

    let mut c = Client::start();
    c.send(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"file://{}"}}}}"#,
        dir.display()
    ));
    let init = c.read();
    assert!(init.contains("capabilities"), "{}", init);

    // 打开 b.heng：此时 Qty 存在 → 无 E503
    c.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","text":{}}}}}}}"#,
        uri_b,
        serde_json::json!(b_text)
    ));
    let first = c.read();
    assert!(!first.contains("E503"), "初始不应报 E503: {}", first);

    // 打开 a.heng 并把它改空（去掉 Qty）
    c.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","text":"type Qty = Int(min: 1);\n"}}}}}}"#,
        uri_a
    ));
    // 读掉 a 的诊断推送（didOpen 会推送所有已打开文档，可能有 2 条）
    let _ = c.read();
    let _ = c.read();

    c.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{}"}},"contentChanges":[{{"text":""}}]}}}}"#,
        uri_a
    ));
    // 现在 b.heng 应收到 E503（跨文件）；可能先收到 a 的诊断推送
    let mut seen_b = false;
    for _ in 0..3 {
        let msg = c.read();
        if msg.contains(&uri_b) && msg.contains("E503") {
            seen_b = true;
            break;
        }
    }
    assert!(seen_b, "改 a.heng 后 b.heng 应收到跨文件 E503");

    c.finish();
}
