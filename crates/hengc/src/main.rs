use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hengc::checks::check_source;
use hengc::diagnostic::{Diagnostic, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Json,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("hengc: {}", msg);
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.is_empty() {
        return Err("用法: hengc check [--format text|json] <文件>...".to_string());
    }
    if args[0] != "check" {
        return Err(format!("未知子命令 '{}'，仅支持 check", args[0]));
    }
    let mut idx = 1usize;
    let mut format = Format::Text;
    while idx < args.len() && args[idx].starts_with("--") {
        match args[idx].as_str() {
            "--format" => {
                idx += 1;
                let v = args
                    .get(idx)
                    .ok_or_else(|| "--format 需要取值".to_string())?;
                format = match v.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    other => return Err(format!("未知格式 '{}'", other)),
                };
                idx += 1;
            }
            other => return Err(format!("未知选项 '{}'", other)),
        }
    }
    let paths: Vec<String> = args[idx..].to_vec();
    let files = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        paths.iter().map(PathBuf::from).collect()
    };
    if files.is_empty() {
        return Err("没有可检查的 .heng 文件".to_string());
    }

    let mut diags: Vec<Diagnostic> = Vec::new();
    for f in &files {
        let src =
            std::fs::read_to_string(f).map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
        diags.extend(check_source(&src));
    }
    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));

    let errors = diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diags.len() - errors;

    match format {
        Format::Text => {
            for d in &diags {
                println!(
                    "[line {}] [{}] {} ({}): {}",
                    d.line,
                    d.severity.as_str(),
                    d.code,
                    d.rule,
                    d.message
                );
            }
        }
        Format::Json => {
            let items: Vec<serde_json::Value> = diags
                .iter()
                .map(|d| {
                    serde_json::json!({
                        "code": d.code,
                        "severity": d.severity.as_str(),
                        "rule": d.rule,
                        "line": d.line,
                        "message": d.message,
                    })
                })
                .collect();
            let out = serde_json::json!({
                "diagnostics": items,
                "summary": { "errors": errors, "warnings": warnings },
            });
            println!(
                "{}",
                serde_json::to_string(&out).map_err(|e| e.to_string())?
            );
        }
    }

    if errors > 0 {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::from(0))
    }
}

fn collect_heng_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(collect_heng_files(&p));
        } else if p.extension().and_then(|s| s.to_str()) == Some("heng") {
            out.push(p);
        }
    }
    out.sort();
    out
}
