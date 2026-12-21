//! effects 白名单检查：E201 未声明的副作用、E202 写范围超限。

use crate::ast::ProgramAst;
use crate::checks::extract;
use crate::diagnostic::{codes, Diagnostic};

/// 检查 impl 中的写调用与 outbox 调用是否在 `effects` 中声明。
pub fn check_effects(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        let db_calls = extract::collect_db_calls(&rule.impl_body);
        for wr in &db_calls {
            let expected = format!("db.{}", wr.entity);
            // 写调用必须声明 write(...)，只读调用必须声明 read(...)。
            let required_kind = if wr.is_write { "write" } else { "read" };
            let declared = rule
                .effects
                .iter()
                .any(|e| e.kind == required_kind && e.target == expected);
            if !declared {
                diags.push(Diagnostic::error(
                    codes::E201_UNDECLARED_EFFECT,
                    &rule.name,
                    wr.line,
                    format!(
                        "{} db.{}.{}() 未在 effects 中声明 {}({})",
                        if wr.is_write {
                            "写操作"
                        } else {
                            "读操作"
                        },
                        wr.entity,
                        wr.method,
                        required_kind,
                        expected
                    ),
                ));
            }
            if wr.is_write && (wr.method.contains("all") || wr.method.contains("many")) {
                diags.push(Diagnostic::error(
                    codes::E202_EFFECT_SCOPE_EXCEEDED,
                    &rule.name,
                    wr.line,
                    format!("方法 '{}' 可能超出单行写范围", wr.method),
                ));
            }
        }
        for ob in &extract::collect_outbox_calls(&rule.impl_body) {
            let declared = rule.effects.iter().any(|e| {
                e.kind == "emit"
                    && (e.target == format!("event.{}", ob.event_name) || e.target == ob.event_name)
            });
            if !declared {
                diags.push(Diagnostic::error(
                    codes::E201_UNDECLARED_EFFECT,
                    &rule.name,
                    ob.line,
                    format!(
                        "outbox 事件 '{}' 未在 effects 中声明 emit(event.{})",
                        ob.event_name, ob.event_name
                    ),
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
    fn detects_undeclared_write_e201() {
        let src = r#"
        rule A() {
          effects { read(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        let diags = check_source(src);
        let d = diags
            .iter()
            .find(|d| d.code == codes::E201_UNDECLARED_EFFECT)
            .expect("应有 E201");
        assert_eq!(d.rule, "A");
        assert_eq!(d.line, 4);
    }

    #[test]
    fn detects_undeclared_outbox_event_e201() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { outbox.enqueue(event.StockReserved(order_id)); }
        }
        "#;
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E201_UNDECLARED_EFFECT));
    }

    #[test]
    fn declared_write_passes() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id, max_rows: 1); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        // 只断言没有 Error 级诊断：W103（缺 ensures）是 Task 8 引入的警告，
        // 它对本例同样成立（声明了 write 却没写契约）。
        let errors: Vec<_> = check_source(src)
            .into_iter()
            .filter(|d| d.severity == crate::diagnostic::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "得到 {:?}", errors);
    }

    #[test]
    fn detects_scope_exceeded_e202() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.delete_all(); }
        }
        "#;
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E202_EFFECT_SCOPE_EXCEEDED));
    }

    #[test]
    fn read_call_requires_read_declaration() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.get(sku_id); }
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::E201_UNDECLARED_EFFECT && d.message.contains("读操作")));
    }

    #[test]
    fn declared_read_passes() {
        let src = r#"
        rule A() {
          effects { read(db.Sku, by: sku_id); }
          impl @ai { db.Sku.get(sku_id); }
        }
        "#;
        let errors: Vec<_> = check_source(src)
            .into_iter()
            .filter(|d| d.severity == crate::diagnostic::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "得到 {:?}", errors);
    }
}
