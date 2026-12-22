//! 状态机检查：E101 非法跃迁、W102 缺并发守卫。

use crate::ast::ProgramAst;
use crate::checks::extract;
use crate::diagnostic::{codes, Diagnostic};

/// 判定一个跃迁目标是否合法。
///
/// 目标状态可以写成限定名（`ReservationStatus.Reserved`）或裸名（`Reserved`）。
/// - 限定名：限定部分必须是某个已声明的 `state`，且该 state 的 `transitions`
///   目标集合包含裸名部分。
/// - 裸名：任意已声明 state 的 `transitions` 目标集合包含该名字。
///
/// 跨文件检查：状态跃迁合法性（只看程序事实）。
pub fn check_state_cross(facts: &crate::facts::ProgramFacts, diags: &mut Vec<Diagnostic>) {
    let allowed_targets: Vec<&str> = facts
        .states
        .iter()
        .flat_map(|s| s.transitions.iter().map(|t| t.1.as_str()))
        .collect();
    for rule in &facts.rules {
        for (target, line) in &rule.transitions {
            let ok = match target.split_once('.') {
                // 跃迁是 (from, to) 对：限定名指向该状态自己的跃迁目标。
                Some((state_name, bare)) => facts
                    .states
                    .iter()
                    .any(|s| s.name == state_name && s.transitions.iter().any(|(_, t)| t == bare)),
                None => facts
                    .states
                    .iter()
                    .any(|s| s.transitions.iter().any(|(_, t)| t == target)),
            };
            if !allowed_targets.is_empty() && !ok {
                diags.push(Diagnostic::error(
                    codes::E101_INVALID_TRANSITION,
                    &rule.name,
                    *line,
                    format!(
                        "目标状态 '{}' 不在已声明的合法跃迁集合 {:?} 中",
                        target, allowed_targets
                    ),
                ));
            }
        }
    }
}

/// 检查所有 rule 的状态跃迁调用。
pub fn check_state(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        for tr in &extract::collect_transition_calls(&rule.impl_body) {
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

#[cfg(test)]
mod tests {
    use crate::checks::check_source;
    use crate::diagnostic::codes;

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
    }

    #[test]
    fn qualified_transition_target_is_accepted() {
        // 规范示例中的写法：`transition(res.status, ReservationStatus.Reserved, ...)`
        let src = r#"
        state ReservationStatus {
          Pending;
          Reserved;
          transitions { Pending -> Reserved; }
        }
        rule A() {
          impl @ai { transition(res.status, ReservationStatus.Reserved, expected_version: v); }
        }
        "#;
        let diags = check_source(src);
        assert!(
            !diags
                .iter()
                .any(|d| d.code == codes::E101_INVALID_TRANSITION),
            "限定名目标不应报错，得到 {:?}",
            diags
        );
    }

    #[test]
    fn qualified_transition_target_from_other_state_is_rejected() {
        // 限定名的状态部分所声明的 state 不包含该跃迁时仍应报错。
        let src = r#"
        state ReservationStatus {
          Pending;
          transitions { Pending -> Reserved; }
        }
        state OtherStatus {
          Pending;
          transitions { Pending -> Cancelled; }
        }
        rule A() {
          impl @ai { transition(res.status, OtherStatus.Reserved, expected_version: v); }
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::E101_INVALID_TRANSITION));
    }
}
