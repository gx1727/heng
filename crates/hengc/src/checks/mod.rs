//! 静态检查调度。所有检查模块只读 AST，产出 `Diagnostic`。

pub mod contract;
pub mod effects;
pub mod extract;
pub mod idempotency;
pub mod requires;
pub mod state;
pub mod transaction;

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
    requires::check_requires(ast, &mut diags);
    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));
    diags
}

#[cfg(test)]
pub(crate) fn parse_for_test(src: &str) -> crate::ast::ProgramAst {
    let tokens = crate::lexer::Lexer::new(src).tokenize();
    crate::parser::Parser::new(tokens).parse_program()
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
