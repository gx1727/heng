//! 幂等检查：E403。

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};

/// 检查 `idempotency` 块的声明位置、key 与 replay 策略。
pub fn check_idempotency(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        let idem = match &rule.idempotency {
            Some(i) => i,
            None => continue,
        };
        let param_names: Vec<&str> = rule.params.iter().map(|p| p.name.as_str()).collect();

        if idem.appeared_after_context {
            diags.push(Diagnostic::error(
                codes::E403_IDEMPOTENCY_ORDER,
                &rule.name,
                idem.line,
                "idempotency 必须早于 context 声明，否则幂等键无法参与上下文快照",
            ));
        }
        if !idem.has_key {
            diags.push(Diagnostic::error(
                codes::E403_IDEMPOTENCY_ORDER,
                &rule.name,
                idem.line,
                "idempotency 缺少 key 声明",
            ));
        }
        for field in &idem.key_fields {
            if !param_names.contains(&field.as_str()) {
                diags.push(Diagnostic::error(
                    codes::E403_IDEMPOTENCY_ORDER,
                    &rule.name,
                    idem.line,
                    format!(
                        "idempotency 的 key 字段 '{}' 不在函数签名参数 {:?} 中",
                        field, param_names
                    ),
                ));
            }
        }
        if !idem.has_replay_previous {
            diags.push(Diagnostic::error(
                codes::E403_IDEMPOTENCY_ORDER,
                &rule.name,
                idem.line,
                "idempotency 的 replay 策略必须是 return_previous_result",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    fn e403_count(src: &str) -> usize {
        check_source(src)
            .iter()
            .filter(|d| d.code == codes::E403_IDEMPOTENCY_ORDER)
            .count()
    }

    #[test]
    fn detects_idempotency_after_context() {
        let src = r#"
        rule A() {
          context { sku_before = db.Sku.get(sku_id); }
          idempotency { key: (order_id, sku_id); replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn detects_missing_key() {
        let src = r#"
        rule A() {
          idempotency { replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn detects_key_field_not_in_signature() {
        let src = r#"
        rule A(sku_id: SkuId) {
          idempotency { key: (order_id, sku_id); replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn detects_invalid_replay_strategy() {
        let src = r#"
        rule A(order_id: OrderId) {
          idempotency { key: (order_id); replay: return_error; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn valid_idempotency_passes() {
        let src = r#"
        rule A(order_id: OrderId, sku_id: SkuId) {
          idempotency { key: (order_id, sku_id); replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert_eq!(e403_count(src), 0);
    }
}
