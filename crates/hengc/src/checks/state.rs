//! 状态机检查：E101 非法跃迁、W102 缺并发守卫。

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};

/// 检查所有 rule 的状态跃迁调用。
pub fn check_state(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    let allowed_targets: Vec<&str> = ast
        .states
        .iter()
        .flat_map(|s| s.transitions.iter().map(|t| t.to.as_str()))
        .collect();

    for rule in &ast.rules {
        for tr in &rule.transitions {
            if !allowed_targets.is_empty() && !allowed_targets.contains(&tr.target_state.as_str()) {
                diags.push(Diagnostic::error(
                    codes::E101_INVALID_TRANSITION,
                    &rule.name,
                    tr.line,
                    format!(
                        "目标状态 '{}' 不在已声明的合法跃迁集合 {:?} 中",
                        tr.target_state, allowed_targets
                    ),
                ));
            }
            if !tr.has_concurrency_guard {
                diags.push(Diagnostic::warn(
                    codes::W102_MISSING_CONCURRENCY_GUARD,
                    &rule.name,
                    tr.line,
                    "transition 缺少 expected_version 或 when 并发守卫",
                ));
            }
        }
    }
}
