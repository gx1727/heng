use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hengc::analysis::{classify, rule_param_intervals, Verdict};
use hengc::ast::ProgramAst;
use hengc::diagnostic::{Diagnostic, Severity};
use hengc::lexer::Lexer;
use hengc::parser::Parser;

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
        return Err("用法: hengc check [--format text|json] <文件>...\n       hengc contract [--format text|json] <文件>...".to_string());
    }
    let mut idx = 0usize;
    let command = args[0].clone();
    idx += 1;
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

    match command.as_str() {
        "check" => run_check(&paths, format),
        "contract" => run_contract(&paths, format),
        other => Err(format!("未知子命令 '{}'，仅支持 check 与 contract", other)),
    }
}

/// 读入并解析所有 `.heng` 文件。
fn load_programs(paths: &[String]) -> Result<Vec<ProgramAst>, String> {
    let files = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        paths.iter().map(PathBuf::from).collect()
    };
    if files.is_empty() {
        return Err("没有可检查的 .heng 文件".to_string());
    }
    let mut out = Vec::new();
    for f in &files {
        let src =
            std::fs::read_to_string(f).map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
        let tokens = Lexer::new(&src).tokenize();
        let ast = Parser::new(tokens).parse_program();
        out.push(ast);
    }
    Ok(out)
}

fn run_check(paths: &[String], format: Format) -> Result<ExitCode, String> {
    let programs = load_programs(paths)?;

    let mut diags: Vec<Diagnostic> = Vec::new();
    for ast in &programs {
        diags.extend(hengc::checks::check_ast(ast));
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

fn run_contract(paths: &[String], format: Format) -> Result<ExitCode, String> {
    let programs = load_programs(paths)?;

    let mut rows: Vec<(String, String, &'static str, usize)> = Vec::new();
    for ast in &programs {
        for rule in &ast.rules {
            let contract = match &rule.contract {
                Some(c) => c,
                None => continue,
            };
            let intervals = rule_param_intervals(rule, ast);
            for req in &contract.requires {
                let verdict = match &req.comparison {
                    Some(cmp) => classify(cmp, &intervals).as_str(),
                    None => Verdict::Runtime.as_str(),
                };
                rows.push((rule.name.clone(), req.text.clone(), verdict, req.line));
            }
        }
    }
    let satisfied = rows.iter().filter(|r| r.2 == "satisfied").count();
    let unsatisfiable = rows.iter().filter(|r| r.2 == "unsatisfiable").count();
    let runtime = rows.iter().filter(|r| r.2 == "runtime").count();

    match format {
        Format::Text => {
            for (rule, text, verdict, line) in &rows {
                println!(
                    "{} | requires({}) | {} (line {})",
                    rule, text, verdict, line
                );
            }
        }
        Format::Json => {
            // 按 rule 分组，便于人和 AI 逐条读取。
            let mut groups: Vec<(String, Vec<serde_json::Value>)> = Vec::new();
            for (rule, text, verdict, line) in &rows {
                let entry = serde_json::json!({
                    "text": text,
                    "verdict": verdict,
                    "line": line,
                });
                match groups.iter_mut().find(|(name, _)| name == rule) {
                    Some((_, list)) => list.push(entry),
                    None => groups.push((rule.clone(), vec![entry])),
                }
            }
            let items: Vec<serde_json::Value> = groups
                .into_iter()
                .map(|(rule, requires)| serde_json::json!({ "rule": rule, "requires": requires }))
                .collect();
            let out = serde_json::json!({
                "rules": items,
                "summary": {
                    "satisfied": satisfied,
                    "unsatisfiable": unsatisfiable,
                    "runtime": runtime,
                },
            });
            println!(
                "{}",
                serde_json::to_string(&out).map_err(|e| e.to_string())?
            );
        }
    }

    if unsatisfiable > 0 {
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
