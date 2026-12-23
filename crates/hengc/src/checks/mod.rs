//! 静态检查调度。所有检查模块只读 AST，产出 `Diagnostic`。

pub mod contract;
pub mod effects;
pub mod extract;
pub mod function;
pub mod idempotency;
pub mod modules;
pub mod requires_class;
pub mod service;
pub mod state;
pub mod transaction;

use std::path::PathBuf;

use crate::ast::ProgramAst;
use crate::diagnostic::Diagnostic;
use crate::lexer::Lexer;
use crate::parser::Parser;

/// 对已解析的程序执行全部静态检查，返回按 `(line, code)` 排序的诊断。
pub fn check_ast(ast: &ProgramAst) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    // 跨文件检查走程序事实（增量检查时不需要 AST）。
    let facts = crate::facts::facts_of(ast);
    crate::types::check_types(&facts, &mut diags);
    state::check_state_cross(&facts, &mut diags);
    state::check_state(ast, &mut diags);
    effects::check_effects(ast, &mut diags);
    transaction::check_transactions(ast, &mut diags);
    contract::check_contract(ast, &mut diags);
    idempotency::check_idempotency(ast, &mut diags);
    function::check_function_purity(ast, &mut diags);
    function::check_loops(ast, &mut diags);
    requires_class::check_requires(&facts, &mut diags);
    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));
    diags
}

/// 增量检查：命中缓存的文件不再解析。
///
/// 不变式：增量结果与全量结果逐条相同。
pub fn check_files(
    files: &[std::path::PathBuf],
    cache: Option<&mut crate::cache::CacheFile>,
) -> Vec<Diagnostic> {
    check_files_with_stats(files, cache).0
}

/// 增量检查 + 统计信息。
pub fn check_files_with_stats(
    files: &[std::path::PathBuf],
    mut cache: Option<&mut crate::cache::CacheFile>,
) -> (Vec<Diagnostic>, CheckStats) {
    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut facts: Vec<crate::facts::ProgramFacts> = Vec::new();
    let mut stats = CheckStats::default();

    for f in files {
        let key = f.to_string_lossy().to_string();
        let content = match std::fs::read_to_string(f) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let hash = crate::cache::hash_content(&content);

        // 命中：复用缓存的诊断与事实，不解析文件。
        let hit = cache
            .as_ref()
            .and_then(|c| c.files.get(&key))
            .filter(|cf| cf.hash == hash);
        if let Some(cf) = hit {
            stats.hit += 1;
            diags.extend(
                cf.diagnostics
                    .iter()
                    .map(crate::cache::DiagnosticExt::to_diagnostic),
            );
            facts.push(cf.facts.clone());
            continue;
        }

        // 未命中：解析 + 文件内检查。
        stats.computed += 1;
        let tokens = Lexer::new(&content).tokenize();
        let ast = Parser::new(tokens).parse_program();
        let mut local: Vec<Diagnostic> = Vec::new();
        state::check_state(&ast, &mut local);
        effects::check_effects(&ast, &mut local);
        transaction::check_transactions(&ast, &mut local);
        contract::check_contract(&ast, &mut local);
        idempotency::check_idempotency(&ast, &mut local);
        function::check_function_purity(&ast, &mut local);
        function::check_loops(&ast, &mut local);
        let f = crate::facts::facts_of(&ast);
        diags.extend(local.iter().cloned());
        facts.push(f.clone());
        if let Some(c) = cache.as_mut() {
            c.files.insert(
                key.clone(),
                crate::cache::CachedFile {
                    hash,
                    diagnostics: local
                        .iter()
                        .map(crate::cache::CachedDiagnostic::from)
                        .collect(),
                    facts: f,
                },
            );
        }
    }

    // 跨文件检查：只需要事实表。
    let merged = crate::facts::merge(facts);
    crate::types::check_types(&merged, &mut diags);
    state::check_state_cross(&merged, &mut diags);
    requires_class::check_requires(&merged, &mut diags);

    sort_diagnostics(&mut diags);
    (diags, stats)
}

/// 增量检查的统计信息。
#[derive(Debug, Clone, Copy, Default)]
pub struct CheckStats {
    /// 命中缓存的文件数。
    pub hit: usize,
    /// 重新解析的文件数。
    pub computed: usize,
}

/// 读一组 `.heng` 文件并合并成 HIR（供需要看到全部声明的检查使用）。
pub fn merged_hir_of_files(files: &[PathBuf]) -> crate::hir::HirProgram {
    let mut hir = crate::hir::HirProgram::default();
    for f in files {
        let text = match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let ast = Parser::new(Lexer::new(&text).tokenize()).parse_program();
        let h = crate::hir::build_hir(&ast);
        hir.types.extend(h.types);
        hir.schemas.extend(h.schemas);
        hir.states.extend(h.states);
        hir.enums.extend(h.enums);
        hir.rules.extend(h.rules);
        hir.functions.extend(h.functions);
        hir.services.extend(h.services);
    }
    hir
}

/// 用内存中的文本做全量检查（含跨文件检查），诊断带所属文件路径。
///
/// LSP 用它做项目级检查——服务器不一定把文档写到磁盘。
pub fn check_texts(
    files: &[(std::path::PathBuf, String)],
) -> Vec<(std::path::PathBuf, Diagnostic)> {
    let mut out: Vec<(std::path::PathBuf, Diagnostic)> = Vec::new();
    let mut facts: Vec<crate::facts::ProgramFacts> = Vec::new();
    // 名字 → 文件：用于把跨文件诊断归属到正确的文件。
    let mut owner: std::collections::HashMap<String, std::path::PathBuf> =
        std::collections::HashMap::new();
    // 解析结果留一份，供程序级检查（service / function / modules）使用。
    let mut asts: Vec<(std::path::PathBuf, ProgramAst)> = Vec::new();
    let mut units: Vec<modules::ModuleUnit> = Vec::new();

    for (path, text) in files {
        let tokens = Lexer::new(text).tokenize();
        let ast = Parser::new(tokens).parse_program();
        let mut local: Vec<Diagnostic> = Vec::new();
        state::check_state(&ast, &mut local);
        effects::check_effects(&ast, &mut local);
        transaction::check_transactions(&ast, &mut local);
        contract::check_contract(&ast, &mut local);
        idempotency::check_idempotency(&ast, &mut local);
        function::check_function_purity(&ast, &mut local);
        function::check_loops(&ast, &mut local);
        for d in local {
            out.push((path.clone(), d));
        }
        for t in &ast.types {
            owner.insert(t.name.clone(), path.clone());
        }
        for st in &ast.states {
            owner.insert(st.name.clone(), path.clone());
        }
        for sc in &ast.schemas {
            owner.insert(sc.entity.clone(), path.clone());
        }
        for r in &ast.rules {
            owner.insert(r.name.clone(), path.clone());
        }
        for e in &ast.enums {
            owner.insert(e.name.clone(), path.clone());
        }
        for f in &ast.functions {
            owner.insert(f.name.clone(), path.clone());
        }
        for svc in &ast.services {
            owner.insert(svc.name.clone(), path.clone());
        }
        // 模块名 = 文件 stem：模块检查的诊断按"引用方模块名"归属。
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            owner.insert(stem.to_string(), path.clone());
        }
        units.push(modules::ModuleUnit {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            imports: ast.imports.iter().map(|i| i.name.clone()).collect(),
            ast: ast.clone(),
        });
        facts.push(crate::facts::facts_of(&ast));
        asts.push((path.clone(), ast));
    }

    // 跨文件检查：诊断按 rule 名归属到文件。
    let merged = crate::facts::merge(facts);
    let mut cross: Vec<Diagnostic> = Vec::new();
    crate::types::check_types(&merged, &mut cross);
    state::check_state_cross(&merged, &mut cross);
    requires_class::check_requires(&merged, &mut cross);
    let fallback = files.first().map(|(p, _)| p.clone()).unwrap_or_default();
    for d in cross {
        let path = owner
            .get(&d.rule)
            .cloned()
            .unwrap_or_else(|| fallback.clone());
        out.push((path, d));
    }

    // 程序级检查（与 CLI `hengc check` 同口径）：service / function / modules。
    let mut hir = crate::hir::HirProgram::default();
    for (_, ast) in &asts {
        let h = crate::hir::build_hir(ast);
        hir.types.extend(h.types);
        hir.schemas.extend(h.schemas);
        hir.states.extend(h.states);
        hir.enums.extend(h.enums);
        hir.rules.extend(h.rules);
        hir.functions.extend(h.functions);
        hir.services.extend(h.services);
    }
    let mut program: Vec<Diagnostic> = Vec::new();
    // LSP 没有工程清单 → EntryMode::Auto（W110 不会出现）。
    program.extend(service::check_service(&hir));
    program.extend(function::check_function_program(&hir));
    program.extend(modules::check_modules(&units));
    for d in program {
        let path = owner
            .get(&d.rule)
            .cloned()
            .unwrap_or_else(|| fallback.clone());
        out.push((path, d));
    }
    out
}

/// 诊断排序：确定性输出。
pub fn sort_diagnostics(diags: &mut [Diagnostic]) {
    diags.sort_by(|a, b| {
        a.line
            .cmp(&b.line)
            .then(a.code.cmp(b.code))
            .then(a.rule.cmp(&b.rule))
            .then(a.message.cmp(&b.message))
    });
}

/// 对源文本执行词法、语法与静态检查。
pub fn check_source(src: &str) -> Vec<Diagnostic> {
    let tokens = Lexer::new(src).tokenize();
    let ast = Parser::new(tokens).parse_program();
    check_ast(&ast)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::codes;

    fn codes_of(src: &str) -> Vec<String> {
        check_source(src)
            .into_iter()
            .map(|d| d.code.to_string())
            .collect()
    }

    #[test]
    fn detects_invalid_transition_e101() {
        let src = r#"
        state S { Pending; transitions { Pending -> Reserved; } }
        rule A() {
          impl @ai { transition(res.status, Consumed, expected_version: v); }
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::E101_INVALID_TRANSITION));
        assert_eq!(
            diags
                .iter()
                .find(|d| d.code == codes::E101_INVALID_TRANSITION)
                .map(|d| d.line),
            Some(4)
        );
    }

    #[test]
    fn detects_missing_concurrency_guard_w102() {
        let src = r#"
        state S { Pending; transitions { Pending -> Reserved; } }
        rule A() {
          impl @ai { transition(res.status, Reserved); }
        }
        "#;
        assert!(codes_of(src)
            .iter()
            .any(|c| c == codes::W102_MISSING_CONCURRENCY_GUARD));
    }

    #[test]
    fn valid_transition_produces_no_diagnostics() {
        let src = r#"
        state S { Pending; transitions { Pending -> Reserved; } }
        rule A() {
          impl @ai { transition(res.status, Reserved, expected_version: v); }
        }
        "#;
        assert!(
            check_source(src).is_empty(),
            "期望零诊断, 得到 {:?}",
            check_source(src)
        );
    }

    #[test]
    fn diagnostics_are_sorted_by_line_then_code() {
        let src = r#"
        rule A() {
          impl @ai { transition(x, Y); transition(a, B); }
        }
        "#;
        let diags = check_source(src);
        let keys: Vec<(usize, &str)> = diags.iter().map(|d| (d.line, d.code)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn empty_source_produces_no_diagnostics() {
        assert!(check_source("").is_empty());
        assert!(check_source("// 只有注释\n").is_empty());
    }
}
