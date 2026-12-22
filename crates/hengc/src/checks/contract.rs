//! 契约检查：E401 契约不可验证、E402 context 副作用、E405 after 快照缺失、W103 缺 ensures。
//!
//! 核心语义（见 `docs/design/overview.md` §3.4）：
//! - `*_after` 快照由 impl 中对应实体的写调用的**具名参数**合成；
//! - `ensures` 引用的 `X_after` 若没有对应写操作 → E405；
//! - `ensures` 引用的 `X_after.field` 若 field 不在写调用参数中 → E401；
//! - 失败路径（`result.is_err()`）若未保持 `*_before` 快照 → E401。

use crate::ast::{ProgramAst, RuleDecl};
use crate::checks::extract;
use crate::diagnostic::{codes, Diagnostic};

/// 方法名是否属于写/初始化类操作（出现在 `context` 中即为副作用）。
fn is_write_method(m: &str) -> bool {
    m.starts_with("set_")
        || m.starts_with("insert")
        || m.starts_with("update")
        || m.starts_with("delete")
        || m.ends_with("_all")
        || m.ends_with("_many")
        || m == "upsert"
        || m == "get_or_init"
        || m == "increment"
        || m == "decrement"
}

/// 收集 rule 中 `X_before` → 实体的映射。
fn before_entities(rule: &RuleDecl) -> Vec<(String, String)> {
    rule.context_bindings
        .iter()
        .filter_map(|cb| {
            let base = cb.name.strip_suffix("_before")?;
            let entity = cb.entity.clone()?;
            Some((base.to_string(), entity))
        })
        .collect()
}

/// 列出 impl 的写操作实体，用于诊断提示。
fn write_targets_hint(written: &[String]) -> String {
    if written.is_empty() {
        "（无）".to_string()
    } else {
        written
            .iter()
            .map(|e| format!("db.{}", e))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// 收集 rule 中所有写调用涉及的实体。
fn written_entities(rule: &RuleDecl) -> Vec<String> {
    extract::collect_db_calls(&rule.impl_body)
        .iter()
        .filter(|w| w.is_write)
        .map(|w| w.entity.clone())
        .collect()
}

/// 检查 rule 的契约完整性与 context 只读性。
pub fn check_contract(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        // ---- E402：context 中出现副作用 ----
        for cb in &rule.context_bindings {
            if let Some(method) = &cb.method {
                if is_write_method(method) {
                    diags.push(Diagnostic::error(
                        codes::E402_CONTEXT_SIDE_EFFECT,
                        &rule.name,
                        cb.line,
                        format!(
                            "context 绑定 '{}' 调用了写操作 db.{}.{}()；上下文必须只读",
                            cb.name,
                            cb.entity.clone().unwrap_or_default(),
                            method
                        ),
                    ));
                }
            }
        }

        let contract = match &rule.contract {
            Some(c) => c,
            None => {
                // 无 contract：若有写效果则 W103。
                if rule.effects.iter().any(|e| e.kind == "write") {
                    diags.push(Diagnostic::warn(
                        codes::W103_MISSING_ENSURES,
                        &rule.name,
                        rule.line,
                        "rule 声明了 write 效果但没有 contract 块，缺少写后不变量",
                    ));
                }
                continue;
            }
        };

        let before_map = before_entities(rule);
        let written = written_entities(rule);

        // ---- E405 / E401：after 引用与写操作的对应关系 ----
        for ar in &contract.after_refs {
            // 找到 `X_before` 对应的实体；没有快照时退化为按名字匹配写调用。
            let entity = before_map
                .iter()
                .find(|(base, _)| *base == ar.base)
                .map(|(_, e)| e.clone())
                .or_else(|| {
                    written
                        .iter()
                        .find(|e| e.to_lowercase() == ar.base.to_lowercase())
                        .cloned()
                });
            match entity {
                Some(entity) => {
                    if !written.contains(&entity) {
                        diags.push(Diagnostic::error(
                            codes::E405_AFTER_SNAPSHOT_MISSING,
                            &rule.name,
                            ar.line,
                            format!(
                                "ensures 引用了 '{}_after'（对应实体 '{}'），但 impl 里没有对 '{}' 的写操作，after 值无从合成；impl 中的写操作: {}",
                                ar.base, entity, entity, write_targets_hint(&written)
                            ),
                        ));
                        continue;
                    }
                    // after 字段必须能被写调用的参数合成
                    if let Some(field) = &ar.field {
                        let db_calls = extract::collect_db_calls(&rule.impl_body);
                        let writable_fields: Vec<&str> = db_calls
                            .iter()
                            .filter(|w| w.is_write && w.entity == entity)
                            .flat_map(|w| w.args.iter().map(|(n, _)| n.as_str()))
                            .collect();
                        if !writable_fields.contains(&field.as_str()) {
                            diags.push(Diagnostic::error(
                                codes::E401_CONTRACT_UNVERIFIABLE,
                                &rule.name,
                                ar.line,
                                format!(
                                    "ensures 引用了 '{}_after.{}'，但实体 '{}' 的写调用未提供字段 '{}'，该不变量不可验证",
                                    ar.base, field, entity, field
                                ),
                            ));
                        }
                    }
                }
                None => {
                    // 既无 before 快照，也无同名实体的写调用：after 值无从合成。
                    diags.push(Diagnostic::error(
                        codes::E405_AFTER_SNAPSHOT_MISSING,
                        &rule.name,
                        ar.line,
                        format!(
                            "ensures 引用了 '{}_after'，但 context 里没有 '{}_before' 快照、impl 里也没有对实体 '{}' 的写操作，after 值无从合成；impl 中的写操作: {}",
                            ar.base, ar.base, ar.base, write_targets_hint(&written)
                        ),
                    ));
                }
            }
        }

        // ---- E401：失败路径未保持 before 快照 ----
        for ens in &contract.ensures {
            if ens.is_err_branch && !ens.preserves_before {
                diags.push(Diagnostic::error(
                    codes::E401_CONTRACT_UNVERIFIABLE,
                    &rule.name,
                    ens.line,
                    "ensures 约束了 result.is_err()，但未关联任何 *_before 快照，失败路径的状态保持无法验证",
                ));
            }
        }

        // ---- W103：有写效果但没有 ensures ----
        if rule.effects.iter().any(|e| e.kind == "write") && contract.ensures.is_empty() {
            diags.push(Diagnostic::warn(
                codes::W103_MISSING_ENSURES,
                &rule.name,
                rule.line,
                "rule 声明了 write 效果但 contract 缺少 ensures，写后不变量未被约束",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_context_side_effect_e402() {
        let src = r#"
        rule A() {
          context { res_before = db.StockReservation.get_or_init(order_id, sku_id); }
          impl @ai {}
        }
        "#;
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E402_CONTEXT_SIDE_EFFECT));
    }

    #[test]
    fn detects_missing_after_write_e405() {
        let src = r#"
        rule A() {
          contract { ensures(result.is_ok() implies wallet_after.balance == 100); }
          effects { write(db.Account, by: account_id); }
          impl @ai {}
        }
        "#;
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E405_AFTER_SNAPSHOT_MISSING));
    }

    #[test]
    fn detects_unpreserved_error_path_e401() {
        let src = r#"
        rule A() {
          contract { ensures(result.is_err() implies wallet_after.balance == 0); }
          effects { write(db.Account, by: account_id); }
          impl @ai {}
        }
        "#;
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E401_CONTRACT_UNVERIFIABLE));
    }

    #[test]
    fn detects_unverifiable_after_field_e401() {
        let src = r#"
        rule A() {
          context { sku_before = db.Sku.get(sku_id); }
          contract {
            ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
            ensures(result.is_err() implies sku_before.available_qty == sku_before.available_qty);
          }
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, version: v); }
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::E401_CONTRACT_UNVERIFIABLE
                && d.message.contains("available_qty")));
    }

    #[test]
    fn warns_missing_ensures_w103() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::W103_MISSING_ENSURES));
    }

    #[test]
    fn complete_contract_passes() {
        let src = r#"
        rule A() {
          context { sku_before = db.Sku.get(sku_id); }
          contract {
            ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
            ensures(result.is_err() implies sku_before.available_qty == sku_before.available_qty);
          }
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        assert!(check_source(src).is_empty(), "得到 {:?}", check_source(src));
    }
}
