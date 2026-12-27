use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hengc::analysis::{classify, rule_param_intervals, Verdict};
use hengc::ast::ProgramAst;
use hengc::diagnostic::Severity;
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
        return Err("用法:\n  hengc check [--format text|json] <文件>...\n  hengc contract [--format text|json] <文件>...\n  hengc coverage [--format text|json] <文件>...\n  hengc build [--out <目录>] [--db memory|sqlite] <文件>...\n  hengc new rule --name <名字> [--in <目录>]\n  hengc spec test [--out <目录>] <文件>...".to_string());
    }
    let mut idx = 0usize;
    let command = args[0].clone();
    idx += 1;
    // 子命令词（`new rule` / `new project` / `spec test`）是子命令的一部分，先跳过它再解析选项。
    let mut new_kind = NewKind::Rule;
    if command == "new" {
        match args.get(1).map(|s| s.as_str()) {
            Some("rule") => {
                new_kind = NewKind::Rule;
                idx = 2;
            }
            Some("project") => {
                new_kind = NewKind::Project;
                idx = 2;
            }
            _ => {
                return Err(
                    "用法: hengc new rule --name <名字> [--in <目录>] 或 hengc new project --name <名字> [--in <目录>]"
                        .to_string(),
                )
            }
        }
    } else if command == "spec" {
        if args.get(1).map(|s| s.as_str()) != Some("test") {
            return Err("用法: hengc spec test [--out <目录>] <文件>...".to_string());
        }
        idx = 2;
    }
    let mut format = Format::Text;
    let mut out_dir: Option<String> = None;
    let mut db_mode: Option<String> = None;
    let mut tests_path: Option<String> = None;
    let mut fill_path: Option<String> = None;
    let mut no_cache = false;
    let mut show_stats = false;
    let mut view_rule: Option<String> = None;
    let mut view_mode: String = "arch".to_string();
    let mut view_format: String = "text".to_string();
    let mut features: Vec<String> = Vec::new();
    let mut rule_name: Option<String> = None;
    let mut rule_in: Option<String> = None;
    let mut project_path: Option<String> = None;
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
                view_format = v.clone();
                idx += 1;
            }
            "--out" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--out 需要取值".to_string())?;
                out_dir = Some(v.clone());
                idx += 1;
            }
            "--features" => {
                idx += 1;
                let v = args
                    .get(idx)
                    .ok_or_else(|| "--features 需要取值".to_string())?;
                features.push(v.clone());
                idx += 1;
            }
            "--rule" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--rule 需要取值".to_string())?;
                view_rule = Some(v.clone());
                idx += 1;
            }
            "--mode" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--mode 需要取值".to_string())?;
                if v != "arch" && v != "impl" {
                    return Err(format!("未知视图模式 '{}'（支持 arch / impl）", v));
                }
                view_mode = v.clone();
                idx += 1;
            }
            "--no-cache" => {
                no_cache = true;
                idx += 1;
            }
            "--stats" => {
                show_stats = true;
                idx += 1;
            }
            "--fill" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--fill 需要取值".to_string())?;
                fill_path = Some(v.clone());
                idx += 1;
            }
            "--tests" => {
                idx += 1;
                let v = args
                    .get(idx)
                    .ok_or_else(|| "--tests 需要取值".to_string())?;
                tests_path = Some(v.clone());
                idx += 1;
            }
            "--name" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--name 需要取值".to_string())?;
                rule_name = Some(v.clone());
                idx += 1;
            }
            "--in" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--in 需要取值".to_string())?;
                rule_in = Some(v.clone());
                idx += 1;
            }
            "--db" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--db 需要取值".to_string())?;
                db_mode = Some(v.clone());
                idx += 1;
            }
            "--project" => {
                idx += 1;
                let v = args
                    .get(idx)
                    .ok_or_else(|| "--project 需要取值".to_string())?;
                project_path = Some(v.clone());
                idx += 1;
            }
            other => return Err(format!("未知选项 '{}'", other)),
        }
    }
    let paths: Vec<String> = args[idx..].to_vec();

    // 源文件来源：`--project` 工程清单，或直接给文件，或（两者都不给时）沿用旧行为扫描当前目录。
    let source = if command == "new" {
        InputSource::Files(Vec::new())
    } else if command == "impact" {
        // `hengc impact <名字> <文件>...`：第一个位置参数是改动名，其余是源文件。
        match resolve_inputs(project_path.as_deref(), &paths[1..]) {
            Ok(s) => s,
            Err(InputError::Usage(msg)) => return Err(msg),
            Err(InputError::Project(e)) => return Ok(report_project_error(&e, format)),
        }
    } else {
        match resolve_inputs(project_path.as_deref(), &paths) {
            Ok(s) => s,
            Err(InputError::Usage(msg)) => return Err(msg),
            Err(InputError::Project(e)) => return Ok(report_project_error(&e, format)),
        }
    };
    let source_files = input_files(&source);
    let project = match &source {
        InputSource::Project(p) => Some(p.as_ref()),
        InputSource::Files(_) => None,
    };

    match command.as_str() {
        "check" => run_check(
            &source_files,
            format,
            no_cache,
            show_stats,
            project.map(|p| p.entry),
        ),
        "contract" => run_contract(&source_files, format),
        "new" => {
            // `hengc new rule --name <R> [--in <目录>]` / `hengc new project --name <名字> [--in <目录>]`
            if !paths.is_empty() {
                return Err(match new_kind {
                    NewKind::Rule => "用法: hengc new rule --name <名字> [--in <目录>]".to_string(),
                    NewKind::Project => {
                        "用法: hengc new project --name <名字> [--in <目录>]".to_string()
                    }
                });
            }
            let name = rule_name.ok_or_else(|| "--name 需要取值".to_string())?;
            let dir = PathBuf::from(rule_in.unwrap_or_else(|| ".".to_string()));
            if let NewKind::Project = new_kind {
                return run_new_project(&name, &dir);
            }
            let out_file = dir.join(format!("{}.heng", name));
            if out_file.exists() {
                return Err(format!("文件已存在，不覆盖: {}", out_file.display()));
            }
            // 扫描目录下的 .heng（排除即将生成的文件）→ HIR → 模板
            let mut hir = hengc::hir::HirProgram::default();
            let mut files = collect_heng_files(&dir);
            files.retain(|f| f != &out_file);
            for f in &files {
                let src = std::fs::read_to_string(f)
                    .map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
                let tokens = Lexer::new(&src).tokenize();
                let ast = Parser::new(tokens).parse_program();
                let h = hengc::hir::build_hir(&ast);
                hir.types.extend(h.types);
                hir.schemas.extend(h.schemas);
                hir.states.extend(h.states);
                hir.enums.extend(h.enums);
                hir.rules.extend(h.rules);
            }
            let text = hengc::template::generate_rule_template(&hir, &name);
            std::fs::write(&out_file, text).map_err(|e| e.to_string())?;
            println!("已生成 {}", out_file.display());
            Ok(ExitCode::from(0))
        }
        "spec" => {
            // `hengc spec test [--out <目录>] [--db <memory|sqlite>] <文件>...`
            // 跳过 `test` 子命令词。
            let programs = load_programs(&source_files)?;
            let mut hir = hengc::hir::HirProgram::default();
            for ast in &programs {
                let h = hengc::hir::build_hir(ast);
                hir.types.extend(h.types);
                hir.schemas.extend(h.schemas);
                hir.states.extend(h.states);
                hir.enums.extend(h.enums);
                hir.rules.extend(h.rules);
            }
            let dir = PathBuf::from(
                out_dir
                    .clone()
                    .unwrap_or_else(|| DEFAULT_OUT_DIR.to_string()),
            );
            let mode = db_mode.clone().unwrap_or_else(|| "memory".to_string());
            run_spec_test(&hir, &dir, &mode, &features, fill_path.as_deref())
        }
        "lsp" => {
            use hengc::lsp::rpc::{parse_message, read_frame};
            use hengc::lsp::server::Server;
            let stdin = std::io::stdin();
            let mut input = stdin.lock();
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            let mut server = Server::new();
            if let Some(p) = project {
                server.set_root(&p.root);
            }
            use std::io::Write;
            // 用 read_frame + parse_message 区分「EOF」与「畸形帧」：
            // EOF 才退出，畸形帧跳过并继续服务。
            while let Some(body) = read_frame(&mut input) {
                let msg = match parse_message(&body) {
                    Some(m) => m,
                    None => continue,
                };
                if !server.handle(&msg, &mut out) {
                    break;
                }
                let _ = out.flush();
            }
            Ok(ExitCode::from(0))
        }
        "view" => {
            let programs = load_programs(&source_files)?;
            let mut hir = hengc::hir::HirProgram::default();
            for ast in &programs {
                let h = hengc::hir::build_hir(ast);
                hir.types.extend(h.types);
                hir.schemas.extend(h.schemas);
                hir.states.extend(h.states);
                hir.enums.extend(h.enums);
                hir.rules.extend(h.rules);
            }
            let covered = match &tests_path {
                Some(p) => read_covered_marks(p)?,
                None => std::collections::HashSet::new(),
            };
            let names: Vec<String> = match &view_rule {
                Some(n) => vec![n.clone()],
                None => hir.rules.iter().map(|r| r.name.clone()).collect(),
            };
            if view_mode == "impl" {
                let views: Vec<hengc::view::ImplView> = names
                    .iter()
                    .filter_map(|n| hengc::view::impl_view(&hir, n, &covered))
                    .collect();
                print!("{}", hengc::view::impl_markdown(&views));
            } else {
                let views: Vec<hengc::view::ArchView> = names
                    .iter()
                    .filter_map(|n| hengc::view::arch_view(&hir, n))
                    .collect();
                print!("{}", hengc::view::arch_markdown(&views));
            }
            Ok(ExitCode::from(0))
        }
        "impact" => {
            // `hengc impact <改动的名字> <文件>...`
            if paths.is_empty() {
                return Err("用法: hengc impact <实体|状态|类型> <文件>...".to_string());
            }
            let changed = paths[0].clone();
            let programs = load_programs(&source_files)?;
            let mut hir = hengc::hir::HirProgram::default();
            for ast in &programs {
                let h = hengc::hir::build_hir(ast);
                hir.types.extend(h.types);
                hir.schemas.extend(h.schemas);
                hir.states.extend(h.states);
                hir.enums.extend(h.enums);
                hir.rules.extend(h.rules);
            }
            let imp = hengc::view::impact_of(&hir, &changed);
            if view_format == "json" {
                let out = serde_json::json!({
                    "changed": imp.changed,
                    "affected": imp.affected,
                    "details": imp.details,
                });
                println!(
                    "{}",
                    serde_json::to_string(&out).map_err(|e| e.to_string())?
                );
            } else {
                println!("变更 {} 的影响范围：", imp.changed);
                if imp.affected.is_empty() {
                    println!("  （没有 rule 依赖它）");
                }
                for d in &imp.details {
                    println!("  {}", d);
                }
            }
            Ok(ExitCode::from(0))
        }
        "coverage" => {
            let programs = load_programs(&source_files)?;
            let mut hir = hengc::hir::HirProgram::default();
            for ast in &programs {
                let h = hengc::hir::build_hir(ast);
                hir.types.extend(h.types);
                hir.schemas.extend(h.schemas);
                hir.states.extend(h.states);
                hir.enums.extend(h.enums);
                hir.rules.extend(h.rules);
            }
            let fmt = match format {
                Format::Json => "json",
                Format::Text => "text",
            };
            // --tests 提供真实测试产物 → 覆盖率才是真的。
            let covered = match &tests_path {
                Some(p) => read_covered_marks(p)?,
                None => std::collections::HashSet::new(),
            };
            print!("{}", hengc::coverage::coverage_report(&hir, &covered, fmt));
            Ok(ExitCode::from(0))
        }
        "build" => {
            let dir = out_dir.unwrap_or_else(|| DEFAULT_OUT_DIR.to_string());
            let mode = db_mode
                .or_else(|| project.map(|p| p.db.clone()))
                .unwrap_or_else(|| "memory".to_string());
            if mode != "memory" && mode != "sqlite" && mode != "postgres" {
                return Err(format!(
                    "未知存储后端 '{}'（支持 memory / sqlite / postgres）",
                    mode
                ));
            }
            let (package_name, entry, custom_main, middleware) = match project {
                Some(p) => {
                    let custom = p.root.join("custom_main.rs");
                    let custom = if custom.is_file() { Some(custom) } else { None };
                    (
                        p.name.clone(),
                        p.entry,
                        custom,
                        p.service.middleware.clone(),
                    )
                }
                None => (
                    "heng_app".to_string(),
                    hengc::project::EntryMode::Demo,
                    None,
                    None,
                ),
            };
            run_build(
                &source_files,
                Path::new(&dir),
                &mode,
                &package_name,
                entry,
                custom_main.as_deref(),
                middleware.as_deref(),
            )
        }
        other => Err(format!(
            "未知子命令 '{}'，仅支持 check、contract、coverage、build 与 new",
            other
        )),
    }
}

/// `hengc new` 的两种形态。
enum NewKind {
    Rule,
    Project,
}

/// 源文件来源：工程清单或直接给定的文件。
enum InputSource {
    Project(Box<hengc::project::Project>),
    Files(Vec<PathBuf>),
}

/// 输入解析失败：用法错误（退出码 2）或工程配置错误（E601，退出码 1）。
enum InputError {
    Usage(String),
    Project(hengc::project::ProjectError),
}

/// 解析源文件来源：`--project` 与位置参数互斥；都不给时沿用旧行为（扫描当前目录）。
fn resolve_inputs(project: Option<&str>, paths: &[String]) -> Result<InputSource, InputError> {
    if let Some(p) = project {
        if !paths.is_empty() {
            return Err(InputError::Usage(
                "--project 与文件路径不能同时使用".to_string(),
            ));
        }
        let proj = hengc::project::load_project(Path::new(p)).map_err(InputError::Project)?;
        return Ok(InputSource::Project(Box::new(proj)));
    }
    if paths.is_empty() {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        if let Some(found) = hengc::project::discover_project(&cwd) {
            let proj = hengc::project::load_project(&found).map_err(InputError::Project)?;
            return Ok(InputSource::Project(Box::new(proj)));
        }
        // 没有工程清单：沿用旧行为，扫描当前目录下的 .heng。
        return Ok(InputSource::Files(Vec::new()));
    }
    Ok(InputSource::Files(
        paths.iter().map(PathBuf::from).collect(),
    ))
}

/// 取出来源对应的文件列表。
fn input_files(source: &InputSource) -> Vec<PathBuf> {
    match source {
        InputSource::Project(p) => p.files.clone(),
        InputSource::Files(f) => f.clone(),
    }
}

/// 工程配置错误 → E601 诊断（写 stdout，退出码 1）。
fn report_project_error(err: &hengc::project::ProjectError, format: Format) -> ExitCode {
    let d = hengc::diagnostic::Diagnostic::error(
        hengc::diagnostic::codes::E601_PROJECT_INVALID,
        "project",
        err.line,
        err.message.clone(),
    );
    match format {
        Format::Text => {
            println!(
                "[line {}] [{}] {} ({}): {}",
                d.line,
                d.severity.as_str(),
                d.code,
                d.rule,
                d.message
            );
        }
        Format::Json => {
            let items = vec![serde_json::json!({
                "code": d.code,
                "severity": d.severity.as_str(),
                "rule": d.rule,
                "line": d.line,
                "message": d.message,
            })];
            let out = serde_json::json!({
                "diagnostics": items,
                "summary": { "errors": 1, "warnings": 0 },
            });
            println!(
                "{}",
                serde_json::to_string(&out)
                    .map_err(|e| e.to_string())
                    .unwrap_or_default()
            );
        }
    }
    ExitCode::from(1)
}

/// `hengc new project --name <名字> [--in <目录>]`：生成工程骨架。
fn run_new_project(name: &str, dir: &Path) -> Result<ExitCode, String> {
    let toml_path = dir.join("heng.toml");
    if toml_path.exists() {
        return Err(format!("文件已存在，不覆盖: {}", toml_path.display()));
    }
    let src_dir = dir.join("src");
    let main_heng = src_dir.join("main.heng");
    if main_heng.exists() {
        return Err(format!("文件已存在，不覆盖: {}", main_heng.display()));
    }
    std::fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    let toml = format!(
        "[project]\nname = \"{}\"\ndb = \"memory\"\nentry = \"auto\"\n\n[service]\nhost = \"127.0.0.1\"\nport = 8080\n\n[sources]\nfiles = [\"src/main.heng\"]\n",
        name
    );
    std::fs::write(&toml_path, toml).map_err(|e| e.to_string())?;
    std::fs::write(
        &main_heng,
        "// 在这里写类型、状态、schema、rule 与 service 块。\ntype Quantity = Int(min: 1);\n",
    )
    .map_err(|e| e.to_string())?;
    println!("已生成 {}", toml_path.display());
    println!("已生成 {}", main_heng.display());
    Ok(ExitCode::from(0))
}

/// 读入并解析所有 `.heng` 文件。
fn load_programs(paths: &[PathBuf]) -> Result<Vec<ProgramAst>, String> {
    let files = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        paths.to_vec()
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

/// `check` 与 `build` 共用的完整静态检查入口。
fn check_all_files(
    files: &[PathBuf],
    entry: Option<hengc::project::EntryMode>,
    cache: Option<&mut hengc::cache::CacheFile>,
) -> (
    Vec<hengc::diagnostic::Diagnostic>,
    hengc::checks::CheckStats,
) {
    let (mut diags, stats) = hengc::checks::check_files_with_stats(files, cache);
    // `service` 与 `function` 的程序级检查需要看到全部声明。
    diags.extend(hengc::checks::service::check_service_files(files, entry));
    diags.extend(hengc::checks::function::check_function_files(files));
    diags.extend(hengc::checks::modules::check_module_files(files));
    hengc::checks::sort_diagnostics(&mut diags);
    (diags, stats)
}

fn run_check(
    paths: &[PathBuf],
    format: Format,
    no_cache: bool,
    show_stats: bool,
    entry: Option<hengc::project::EntryMode>,
) -> Result<ExitCode, String> {
    let started = std::time::Instant::now();

    // 增量：命中缓存的文件不再解析。
    let files: Vec<PathBuf> = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        paths.to_vec()
    };
    if files.is_empty() {
        return Err("没有可检查的 .heng 文件".to_string());
    }
    let use_cache = !no_cache;
    let cache_dir = if use_cache {
        hengc::cache::cache_dir(&project_root(&files))
    } else {
        PathBuf::new()
    };
    let mut cache = if use_cache {
        Some(hengc::cache::load(&cache_dir))
    } else {
        None
    };
    let (diags, stats) = check_all_files(&files, entry, cache.as_mut());
    if use_cache {
        if let Some(c) = cache.as_ref() {
            let _ = hengc::cache::save(&cache_dir, c);
        }
    }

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

    if show_stats {
        eprintln!(
            "[hengc] 检查 {} 个文件（缓存命中 {}，重算 {}），耗时 {:?}",
            files.len(),
            stats.hit,
            stats.computed,
            started.elapsed()
        );
    }
    if errors > 0 {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::from(0))
    }
}

fn run_contract(paths: &[PathBuf], format: Format) -> Result<ExitCode, String> {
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

const DEFAULT_OUT_DIR: &str = "heng-out";

/// 生成项目的 `Cargo.toml`（包名来自工程清单）。
fn project_cargo_toml(name: &str, db_mode: &str) -> String {
    let mut out = format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        name
    );
    match db_mode {
        "sqlite" => out.push_str(
            "\n[dependencies]\nrusqlite = { version = \"0.40\", features = [\"bundled\"] }\n",
        ),
        "postgres" => out.push_str("\n[dependencies]\npostgres = \"0.19\"\n"),
        _ => {}
    }
    out
}

/// 包名 → Rust crate 名（`-` 换成 `_`）。
fn lib_name_of(name: &str) -> String {
    name.replace('-', "_")
}

/// 生成项目的 `src/lib.rs`（供集成测试 `use heng_app::app::*`）。
fn project_lib_rs(db_mode: &str, has_hooks: bool, lib_name: &str) -> String {
    let mut out = String::from("#![allow(dead_code, unused_variables, unused_mut)]\n\n");
    // 让 crate 内部也能用包名引用自己（钩子文件里写 `use <包名>::runtime_http::...`）。
    out.push_str(&format!("extern crate self as {};\n", lib_name));
    out.push_str("\npub mod app;\npub mod runtime;\npub mod runtime_http;\n");
    if has_hooks {
        out.push_str("pub mod hooks;\n");
    }
    if db_mode == "sqlite" {
        out.push_str("pub mod runtime_sqlite;\n");
    }
    if db_mode == "postgres" {
        out.push_str("pub mod runtime_pg;\n");
    }
    out
}

/// 生成项目的 `src/main.rs`。
///
/// `entry = "auto"` 且工程里有 `service` 块时启动 HTTP 服务；否则走演示入口。
fn project_main_rs(lib_name: &str, db_mode: &str, serve: bool) -> String {
    if !serve {
        return format!(
            "#![allow(dead_code, unused_variables, unused_mut)]\n\nuse {lib}::app;\n\nfn main() {{\n    app::print_api();\n    app::run_demo();\n}}\n",
            lib = lib_name
        );
    }
    let backend = match db_mode {
        "sqlite" => format!(
            "std::sync::Arc::new(std::sync::Mutex::new({lib}::runtime_sqlite::SqliteBackend::new(&std::env::var(\"HENG_DB_PATH\").unwrap_or_else(|_| \"heng.db\".to_string()), {lib}::app::schema()).unwrap())) as std::sync::Arc<std::sync::Mutex<dyn {lib}::runtime::Backend>>",
            lib = lib_name
        ),
        "postgres" => format!(
            "std::sync::Arc::new(std::sync::Mutex::new({lib}::runtime_pg::PgBackend::new(&std::env::var(\"HENG_PG_URL\").unwrap_or_else(|_| \"host=localhost port=55432 user=postgres password=heng dbname=heng\".to_string()), {lib}::app::schema()).unwrap())) as std::sync::Arc<std::sync::Mutex<dyn {lib}::runtime::Backend>>",
            lib = lib_name
        ),
        _ => format!(
            "std::sync::Arc::new(std::sync::Mutex::new({lib}::runtime::MemoryBackend::new({lib}::app::schema()))) as std::sync::Arc<std::sync::Mutex<dyn {lib}::runtime::Backend>>",
            lib = lib_name
        ),
    };
    // 内存后端没有既有数据，播种一行默认数据，服务开箱可用；
    // 持久化后端的数据由数据库提供，不播种。
    let seed = if db_mode == "memory" {
        "app::seed(&mut application);"
    } else {
        ""
    };
    format!(
        "#![allow(dead_code, unused_variables, unused_mut)]\n\nuse {lib}::app;\nuse {lib}::runtime_http;\n\nfn main() {{\n    let host = std::env::var(\"HENG_HOST\").unwrap_or_else(|_| \"127.0.0.1\".to_string());\n    let port: u16 = std::env::var(\"HENG_PORT\").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);\n    let backend = {backend};\n    let mut application = app::App::new(backend);\n    {seed}\n    let listener = runtime_http::bind(&host, port).expect(\"绑定端口失败\");\n    println!(\"listening on {{}}\", listener.local_addr().map(|a| a.to_string()).unwrap_or_default());\n    runtime_http::serve_listener(application, listener).expect(\"服务启动失败\");\n}}\n",
        lib = lib_name,
        backend = backend,
        seed = seed
    )
}

/// `hengc build`：生成 cargo 项目并编译，产出原生可执行文件。
fn run_build(
    paths: &[PathBuf],
    out_dir: &Path,
    db_mode: &str,
    package_name: &str,
    entry: hengc::project::EntryMode,
    custom_main: Option<&Path>,
    middleware: Option<&Path>,
) -> Result<ExitCode, String> {
    let files: Vec<PathBuf> = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        paths.to_vec()
    };
    if files.is_empty() {
        return Err("没有可检查的 .heng 文件".to_string());
    }

    // 与 check 共用完整静态闸门：任何 error 都在代码生成与写文件之前终止构建。
    let (diags, _) = check_all_files(&files, Some(entry), None);
    let errors: Vec<_> = diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    if !errors.is_empty() {
        for d in errors {
            println!(
                "[line {}] [{}] {} ({}): {}",
                d.line,
                d.severity.as_str(),
                d.code,
                d.rule,
                d.message
            );
        }
        return Ok(ExitCode::from(1));
    }

    let programs = load_programs(&files)?;
    let mut hir = hengc::hir::HirProgram::default();
    for ast in &programs {
        let h = hengc::hir::build_hir(ast);
        hir.types.extend(h.types);
        hir.schemas.extend(h.schemas);
        hir.states.extend(h.states);
        hir.enums.extend(h.enums);
        hir.rules.extend(h.rules);
        hir.functions.extend(h.functions);
        hir.services.extend(h.services);
    }
    let code = hengc::codegen::generate_types(&hir);
    let printer = hengc::codegen::generate_api_printer(&hir);
    let rules = hengc::codegen::generate_rules(&hir);
    let converters = hengc::codegen::generate_converters(&hir);
    let schema_desc = hengc::codegen::generate_schema_desc(&hir);
    let demo_entry = hengc::codegen::generate_entry(&hir, db_mode);
    let seed = hengc::codegen::generate_seed(&hir);
    let service = hengc::codegen::generate_service_with_hooks(&hir, middleware.is_some());
    let functions = hengc::codegen::generate_functions(&hir);

    // 写出 cargo 项目（零外部依赖，因此 cargo build 完全离线可用）。
    std::fs::create_dir_all(out_dir.join("src")).map_err(|e| e.to_string())?;
    let cargo_toml = project_cargo_toml(package_name, db_mode);
    std::fs::write(out_dir.join("Cargo.toml"), cargo_toml).map_err(|e| e.to_string())?;
    std::fs::write(
        out_dir.join("src/runtime.rs"),
        hengc::codegen::RUNTIME_SOURCE,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        out_dir.join("src/runtime_http.rs"),
        hengc::codegen::HTTP_SOURCE,
    )
    .map_err(|e| e.to_string())?;
    if db_mode == "sqlite" {
        std::fs::write(
            out_dir.join("src/runtime_sqlite.rs"),
            hengc::codegen::RUNTIME_SQLITE_SOURCE,
        )
        .map_err(|e| e.to_string())?;
    }
    if db_mode == "postgres" {
        std::fs::write(
            out_dir.join("src/runtime_pg.rs"),
            hengc::codegen::RUNTIME_PG_SOURCE,
        )
        .map_err(|e| e.to_string())?;
    }
    std::fs::write(
        out_dir.join("src/app.rs"),
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            code, converters, schema_desc, printer, rules, functions, seed, demo_entry, service
        ),
    )
    .map_err(|e| e.to_string())?;
    let lib_name = lib_name_of(package_name);
    std::fs::write(
        out_dir.join("src/lib.rs"),
        project_lib_rs(db_mode, middleware.is_some(), &lib_name),
    )
    .map_err(|e| e.to_string())?;
    if let Some(hooks) = middleware {
        // 钩子是用户手写的 Rust（逃生舱）：原样复制进生成项目。
        let text = std::fs::read_to_string(hooks)
            .map_err(|e| format!("读取 {} 失败: {}", hooks.display(), e))?;
        std::fs::write(out_dir.join("src/hooks.rs"), text).map_err(|e| e.to_string())?;
    }
    let has_service = !hir.services.is_empty();
    let serve = match entry {
        hengc::project::EntryMode::Auto => has_service,
        hengc::project::EntryMode::Demo => false,
        hengc::project::EntryMode::Custom => false,
    };
    if entry == hengc::project::EntryMode::Custom {
        // 逃生舱：用户手写的 main.rs 原样复制（不受契约保护）。
        let custom = custom_main
            .ok_or_else(|| "entry = \"custom\" 需要项目里的 custom_main.rs".to_string())?;
        let text = std::fs::read_to_string(custom)
            .map_err(|e| format!("读取 {} 失败: {}", custom.display(), e))?;
        std::fs::write(out_dir.join("src/main.rs"), text).map_err(|e| e.to_string())?;
    } else {
        std::fs::write(
            out_dir.join("src/main.rs"),
            project_main_rs(&lib_name, db_mode, serve),
        )
        .map_err(|e| e.to_string())?;
    }

    // 编译。
    let manifest = out_dir.join("Cargo.toml");
    if !run_cargo(&["build", "--manifest-path", manifest.to_str().unwrap_or("")]) {
        eprintln!("hengc: 生成的 Rust 代码编译失败");
        return Ok(ExitCode::from(1));
    }
    println!(
        "构建完成: {}",
        out_dir.join(format!("target/debug/{}", lib_name)).display()
    );
    Ok(ExitCode::from(0))
}

/// `hengc spec test`：生成契约边界用例并运行 `cargo test`。
fn run_spec_test(
    hir: &hengc::hir::HirProgram,
    dir: &Path,
    db_mode: &str,
    features: &[String],
    fill: Option<&str>,
) -> Result<ExitCode, String> {
    // 生成项目（若已存在则只更新测试文件）。
    let srcs: Vec<PathBuf> = Vec::new();
    let _ = srcs;
    if !dir.join("Cargo.toml").exists() {
        return Err(format!(
            "{} 下没有 Cargo.toml；请先用 hengc build 生成项目",
            dir.display()
        ));
    }
    let with_props = features.iter().any(|f| f == "proptest");
    let tests = match fill {
        // --fill：只生成缺口（未被已有测试覆盖的契约标记）对应的测试。
        Some(path) => {
            let covered = read_covered_marks(path)?;
            hengc::spectest::generate_tests_for_missing(hir, &covered)
        }
        None => {
            if with_props {
                hengc::spectest::generate_spec_tests_with_props(hir)
            } else {
                hengc::spectest::generate_spec_tests(hir)
            }
        }
    };
    std::fs::create_dir_all(dir.join("tests")).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("tests/spec_generated.rs"), tests).map_err(|e| e.to_string())?;
    // 开启属性测试时给项目加 proptest 依赖与特性。
    if with_props {
        let manifest_path = dir.join("Cargo.toml");
        let manifest = std::fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
        let updated = if manifest.contains("[features]") {
            manifest
        } else {
            format!(
                "{}\n[features]\nproptest = []\n\n[dev-dependencies]\nproptest = \"1\"\n",
                manifest
            )
        };
        std::fs::write(&manifest_path, updated).map_err(|e| e.to_string())?;
    }

    // 运行测试。
    let manifest = dir.join("Cargo.toml");
    let manifest_str = manifest.to_str().unwrap_or("").to_string();
    let ok = if with_props {
        run_cargo(&[
            "test",
            "--features",
            "proptest",
            "--manifest-path",
            &manifest_str,
        ])
    } else {
        run_cargo(&["test", "--manifest-path", &manifest_str])
    };
    if !ok {
        eprintln!("hengc: 生成的契约测试未通过");
        return Ok(ExitCode::from(1));
    }
    let _ = db_mode;
    println!(
        "契约测试通过: {}",
        dir.join("tests/spec_generated.rs").display()
    );
    Ok(ExitCode::from(0))
}

/// 运行 cargo：先试 `--offline`（用本机缓存，hermetic），失败再联网。
/// 返回是否成功。
fn run_cargo(args: &[&str]) -> bool {
    let mut offline: Vec<&str> = vec!["--offline"];
    offline.extend_from_slice(args);
    match std::process::Command::new("cargo").args(&offline).status() {
        Ok(st) if st.success() => return true,
        Ok(_) | Err(_) => {}
    }
    match std::process::Command::new("cargo").args(args).status() {
        Ok(st) => st.success(),
        Err(e) => {
            eprintln!("hengc: 无法启动 cargo: {}", e);
            false
        }
    }
}

/// 读取测试产物（文件或目录下所有 .rs）的契约标记。
fn read_covered_marks(path: &str) -> Result<std::collections::HashSet<String>, String> {
    let p = std::path::Path::new(path);
    if p.is_dir() {
        let mut all = String::new();
        for f in collect_rs_files(p) {
            let text = std::fs::read_to_string(&f)
                .map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
            all.push_str(&text);
            all.push('\n');
        }
        Ok(hengc::coverage::covered_marks(&all))
    } else {
        let text =
            std::fs::read_to_string(p).map_err(|e| format!("读取 {} 失败: {}", p.display(), e))?;
        Ok(hengc::coverage::covered_marks(&text))
    }
}

/// 目录下的所有 .rs 文件（递归）。
fn collect_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(collect_rs_files(&p));
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
    out.sort();
    out
}

/// 项目根目录（所有文件的公共父目录）。
fn project_root(files: &[PathBuf]) -> PathBuf {
    let mut root: Option<PathBuf> = None;
    for f in files {
        let parent = f.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        root = Some(match root {
            Some(r) if r.components().count() <= parent.components().count() => r,
            _ => parent,
        });
    }
    root.unwrap_or_else(|| PathBuf::from("."))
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
