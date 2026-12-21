//! 事务安全检查：E301。

use crate::ast::ProgramAst;
use crate::checks::extract;
use crate::diagnostic::{codes, Diagnostic};

/// 检查 `transaction` 块内是否直接 `return`、是否缺少 `on_abort`。
pub fn check_transactions(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        for tx in &extract::collect_transactions(&rule.impl_body) {
            if tx.has_direct_return {
                diags.push(Diagnostic::error(
                    codes::E301_UNSAFE_TRANSACTION_EXIT,
                    &rule.name,
                    tx.line,
                    "transaction 块内禁止直接使用 return，请改用 raise 触发回滚",
                ));
            }
            if !tx.has_on_abort {
                diags.push(Diagnostic::error(
                    codes::E301_UNSAFE_TRANSACTION_EXIT,
                    &rule.name,
                    tx.line,
                    "transaction 块缺少 on_abort 回滚出口",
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
    fn detects_direct_return_in_transaction_e301() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
              return Err(ReserveError.X);
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        let diags = check_source(src);
        assert!(
            diags
                .iter()
                .any(|d| d.code == codes::E301_UNSAFE_TRANSACTION_EXIT
                    && d.message.contains("return"))
        );
    }

    #[test]
    fn detects_missing_on_abort_e301() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
            }
          }
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(
            |d| d.code == codes::E301_UNSAFE_TRANSACTION_EXIT && d.message.contains("on_abort")
        ));
    }

    #[test]
    fn well_formed_transaction_passes() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        // 只断言没有 Error 级诊断：W103（缺 ensures）对本例同样成立。
        let errors: Vec<_> = check_source(src)
            .into_iter()
            .filter(|d| d.severity == crate::diagnostic::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "得到 {:?}", errors);
    }
}
