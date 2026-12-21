//! 契约覆盖率报告：回答「我的契约写全了吗」。
//!
//! v0.1 只静态判定**写操作是否被 ensures 覆盖**；requires 与跃迁的覆盖率
//! 需要测试产物信息，暂记为「待覆盖」——**不谎报覆盖率**。

use crate::hir::{HirProgram, HirRule};

/// 一条写操作的覆盖情况。
#[derive(Debug, Clone)]
pub struct WriteCoverage {
    pub entity: String,
    pub method: String,
    pub covered: bool,
    pub note: String,
}

/// 一条 rule 的覆盖情况。
#[derive(Debug, Clone)]
pub struct RuleCoverage {
    pub rule: String,
    pub writes: Vec<WriteCoverage>,
    pub requires_total: usize,
    pub transitions_total: usize,
    pub gaps: Vec<String>,
}

/// 计算覆盖率。
pub fn compute_coverage(hir: &HirProgram) -> Vec<RuleCoverage> {
    hir.rules.iter().map(coverage_of_rule).collect()
}

fn coverage_of_rule(r: &HirRule) -> RuleCoverage {
    let mut writes = Vec::new();
    let mut gaps = Vec::new();

    // impl 里的实际写调用。
    let calls = crate::checks::extract::collect_db_calls(&r.body);
    for w in calls.iter().filter(|w| w.is_write) {
        // 该实体的写操作是否被某个 ensures 的 after 引用覆盖。
        let covered = r.contract.ensures.iter().any(|e| {
            e.text.contains("_after")
                && r.context.iter().any(|c| {
                    c.entity.as_deref() == Some(w.entity.as_str())
                        && e.text
                            .contains(&format!("{}_after", c.name.trim_end_matches("_before")))
                })
        });
        let note = if covered {
            "已被 ensures 覆盖".to_string()
        } else {
            format!(
                "写操作 db.{}.{}() 没有对应的 ensures 不变量",
                w.entity, w.method
            )
        };
        if !covered {
            gaps.push(note.clone());
        }
        writes.push(WriteCoverage {
            entity: w.entity.clone(),
            method: w.method.clone(),
            covered,
            note,
        });
    }

    // effects 声明了但 impl 没用到（反向缺口）。
    for e in &r.effects {
        if e.kind != "write" {
            continue;
        }
        let entity = e.target.strip_prefix("db.").unwrap_or(&e.target);
        if !calls.iter().any(|w| w.is_write && w.entity == entity) {
            gaps.push(format!(
                "effects 声明了 write({}) 但实现里没有对应写操作",
                e.target
            ));
        }
    }

    let requires_total = r.contract.requires.len();
    let transitions_total = crate::checks::extract::collect_transition_calls(&r.body).len();
    if requires_total > 0 {
        gaps.push(format!(
            "{} 条 requires 尚未被 Spec-to-Test 覆盖",
            requires_total
        ));
    }
    if transitions_total > 0 {
        gaps.push(format!(
            "{} 处状态跃迁尚未被 Spec-to-Test 覆盖",
            transitions_total
        ));
    }

    RuleCoverage {
        rule: r.name.clone(),
        writes,
        requires_total,
        transitions_total,
        gaps,
    }
}

/// 生成报告文本（`text` 或 `json`）。
pub fn coverage_report(hir: &HirProgram, format: &str) -> String {
    let coverages = compute_coverage(hir);
    let gaps: Vec<&str> = coverages
        .iter()
        .flat_map(|c| c.gaps.iter().map(|g| g.as_str()))
        .collect();
    if format == "json" {
        let rules: Vec<serde_json::Value> = coverages
            .iter()
            .map(|c| {
                let writes: Vec<serde_json::Value> = c
                    .writes
                    .iter()
                    .map(|w| {
                        serde_json::json!({
                            "entity": w.entity,
                            "method": w.method,
                            "covered": w.covered,
                            "note": w.note,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "rule": c.rule,
                    "writes": writes,
                    "requires_total": c.requires_total,
                    "transitions_total": c.transitions_total,
                    "gaps": c.gaps,
                })
            })
            .collect();
        let out = serde_json::json!({
            "rules": rules,
            "gaps": gaps,
            "summary": { "rules": coverages.len(), "gaps": gaps.len() },
        });
        return serde_json::to_string(&out).unwrap_or_default();
    }

    let mut out = String::new();
    out.push_str("=== 契约覆盖率 ===\n");
    for c in &coverages {
        out.push_str(&format!("rule {}\n", c.rule));
        for w in &c.writes {
            out.push_str(&format!(
                "  [{}] db.{}.{}() — {}\n",
                if w.covered { "覆盖" } else { "缺口" },
                w.entity,
                w.method,
                w.note
            ));
        }
        if c.gaps.is_empty() {
            out.push_str("  （无缺口）\n");
        }
    }
    out.push_str(&format!(
        "共 {} 条 rule，{} 个缺口\n",
        coverages.len(),
        gaps.len()
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn hir(src: &str) -> HirProgram {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        crate::hir::build_hir(&ast)
    }

    #[test]
    fn write_without_ensures_is_a_gap() {
        let h = hir("type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } }
             rule R(sku_id: SkuId) {
               effects { write(db.Sku, by: sku_id); }
               impl @ai { db.Sku.set_x(id: sku_id); }
             }");
        let c = compute_coverage(&h);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].writes.len(), 1);
        assert!(!c[0].writes[0].covered);
        assert!(!c[0].gaps.is_empty());
    }

    #[test]
    fn write_covered_by_ensures_is_not_a_gap() {
        let h = hir("type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; qty: Int; } }
             rule R(sku_id: SkuId) {
               context { sku_before = db.Sku.get(sku_id); }
               contract { ensures(result.is_ok() implies sku_after.qty == sku_before.qty - 1); }
               effects { write(db.Sku, by: sku_id); }
               impl @ai { db.Sku.set_qty(id: sku_id, qty: 1); }
             }");
        let c = compute_coverage(&h);
        assert_eq!(c[0].writes.len(), 1);
        assert!(c[0].writes[0].covered, "{:?}", c[0].gaps);
    }

    #[test]
    fn report_is_deterministic() {
        let h = hir("type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } }
             rule R(sku_id: SkuId) {
               effects { write(db.Sku, by: sku_id); }
               impl @ai { db.Sku.set_x(id: sku_id); }
             }");
        assert_eq!(coverage_report(&h, "text"), coverage_report(&h, "text"));
        assert_eq!(coverage_report(&h, "json"), coverage_report(&h, "json"));
    }
}
