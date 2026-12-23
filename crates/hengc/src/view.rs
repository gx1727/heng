//! 双视图：架构/契约视图（给人）与实现/证据视图（给 AI）。
//!
//! 架构视图只呈现契约与结构，**不含实现代码**；风险标记直接复用 coverage 的判定，
//! 保证两处结论一致。

use crate::hir::{HirProgram, HirRule};

/// 数据流的一条边。
#[derive(Debug, Clone)]
pub struct DataFlowEdge {
    pub from: String,
    pub to: String,
    pub label: String,
}

/// 一条 rule 的架构视图。
#[derive(Debug, Clone)]
pub struct ArchView {
    pub rule: String,
    pub intent: Option<String>,
    pub signature: String,
    pub states: Vec<String>,
    pub transitions: Vec<(String, String)>,
    pub requires: Vec<String>,
    pub checks: Vec<String>,
    pub ensures: Vec<String>,
    pub effects: Vec<(String, String)>,
    pub data_flow: Vec<DataFlowEdge>,
    pub risks: Vec<String>,
}

/// 生成一条 rule 的架构视图。
pub fn arch_view(hir: &HirProgram, rule_name: &str) -> Option<ArchView> {
    let r = hir.rules.iter().find(|r| r.name == rule_name)?;
    Some(arch_view_of(hir, r))
}

fn arch_view_of(hir: &HirProgram, r: &HirRule) -> ArchView {
    let params: Vec<String> = r
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let signature = format!(
        "{}({}){}",
        r.name,
        params.join(", "),
        match &r.return_type {
            Some(t) => format!(" -> {}", t),
            None => String::new(),
        }
    );

    // 状态机：rule 涉及的跃迁目标所属的状态。
    let transitions = crate::checks::extract::collect_transition_calls(&r.body);
    let mut states: Vec<String> = Vec::new();
    let mut edges: Vec<(String, String)> = Vec::new();
    for t in &transitions {
        let base = t.target_state.split('.').next().unwrap_or("").to_string();
        if base.is_empty() {
            continue;
        }
        if !states.contains(&base) {
            states.push(base.clone());
        }
        if let Some(st) = hir.states.iter().find(|s| s.name == base) {
            for (f, to) in &st.transitions {
                let edge = (f.clone(), to.clone());
                if !edges.contains(&edge) {
                    edges.push(edge);
                }
            }
        }
    }

    // 数据流：context 读取 → 实现 → 写/事件。
    let mut flow: Vec<DataFlowEdge> = Vec::new();
    for c in &r.context {
        let entity = c.entity.clone().unwrap_or_default();
        if !entity.is_empty() {
            flow.push(DataFlowEdge {
                from: format!("db.{}", entity),
                to: "impl".to_string(),
                label: format!("读取 {}", c.name),
            });
        }
    }
    for w in crate::checks::extract::collect_db_calls(&r.body) {
        if w.is_write {
            flow.push(DataFlowEdge {
                from: "impl".to_string(),
                to: format!("db.{}", w.entity),
                label: format!("写入 {}", w.method),
            });
        }
    }

    let effects = r
        .effects
        .iter()
        .map(|e| (e.kind.clone(), e.target.clone()))
        .collect();

    // 风险标记与 coverage 报告一致（写覆盖是静态可判定的，不需要测试产物）。
    let empty = std::collections::HashSet::new();
    let risks = crate::coverage::compute_coverage(hir, &empty)
        .into_iter()
        .find(|c| c.rule == r.name)
        .map(|c| c.gaps)
        .unwrap_or_default();

    ArchView {
        rule: r.name.clone(),
        intent: r.intent.clone(),
        signature,
        states,
        transitions: edges,
        requires: r.contract.requires.iter().map(|q| q.text.clone()).collect(),
        checks: r.contract.checks.clone(),
        ensures: r.contract.ensures.iter().map(|e| e.text.clone()).collect(),
        effects,
        data_flow: flow,
        risks,
    }
}

/// 输出架构视图（Markdown）。
pub fn arch_markdown(views: &[ArchView]) -> String {
    let mut out = String::new();
    out.push_str("# 契约架构视图\n\n");
    for v in views {
        out.push_str(&format!("## rule {}\n\n", v.rule));
        if let Some(i) = &v.intent {
            out.push_str(&format!("- **意图**：{}\n", i));
        }
        out.push_str(&format!("- **签名**：`{}`\n", v.signature));
        out.push_str("\n### 状态机\n\n");
        if v.transitions.is_empty() {
            out.push_str("（无状态跃迁）\n\n");
        } else {
            out.push_str("```mermaid\nstateDiagram-v2\n");
            for (f, t) in &v.transitions {
                out.push_str(&format!("    {} --> {}\n", mermaid_id(f), mermaid_id(t)));
            }
            out.push_str("```\n\n");
        }
        out.push_str("### 契约\n\n");
        out.push_str("- requires:\n");
        for r in &v.requires {
            out.push_str(&format!("  - `{}`\n", r));
        }
        out.push_str("- checks:\n");
        for c in &v.checks {
            out.push_str(&format!("  - `{}`\n", c));
        }
        out.push_str("- ensures:\n");
        for e in &v.ensures {
            out.push_str(&format!("  - `{}`\n", e));
        }
        out.push_str("\n### 能力（effects）\n\n");
        for (kind, target) in &v.effects {
            out.push_str(&format!("- {} `{}`\n", kind, target));
        }
        out.push_str("\n### 数据流\n\n");
        if v.data_flow.is_empty() {
            out.push_str("（无）\n\n");
        } else {
            out.push_str("```mermaid\nflowchart LR\n");
            for e in &v.data_flow {
                out.push_str(&format!(
                    "    {} -->|{}| {}\n",
                    mermaid_id(&e.from),
                    e.label,
                    mermaid_id(&e.to)
                ));
            }
            out.push_str("```\n\n");
        }
        if !v.risks.is_empty() {
            out.push_str("### 风险标记\n\n");
            for r in &v.risks {
                out.push_str(&format!("- ⚠ {}\n", r));
            }
            out.push('\n');
        }
    }
    out
}

/// Mermaid 节点 id：只保留安全字符。
fn mermaid_id(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "n".to_string()
    } else {
        cleaned
    }
}

/// 一条 rule 的实现/证据视图。
#[derive(Debug, Clone)]
pub struct ImplView {
    pub rule: String,
    pub intent: Option<String>,
    pub params: Vec<(String, String)>,
    /// 实现里每条语句的摘要（不给完整代码，避免与实现本身重复）。
    pub body_summary: Vec<String>,
    pub db_calls: Vec<String>,
    pub transitions: Vec<String>,
    pub requires_covered: usize,
    pub requires_total: usize,
    pub transitions_covered: usize,
    pub transitions_total: usize,
    pub uncovered: Vec<String>,
    pub risks: Vec<String>,
}

/// 生成一条 rule 的实现/证据视图。
///
/// 证据来自：coverage 的写覆盖判定 + 测试产物的契约标记。
pub fn impl_view(
    hir: &HirProgram,
    rule_name: &str,
    covered: &std::collections::HashSet<String>,
) -> Option<ImplView> {
    let r = hir.rules.iter().find(|r| r.name == rule_name)?;
    let cov = crate::coverage::compute_coverage(hir, covered)
        .into_iter()
        .find(|c| c.rule == rule_name);

    let mut requires_covered = 0;
    let mut uncovered: Vec<String> = Vec::new();
    for req in &r.contract.requires {
        if covered.contains(&format!("requires {}", req.text)) {
            requires_covered += 1;
        } else {
            uncovered.push(format!("requires({}) 未被测试覆盖", req.text));
        }
    }
    let transitions = crate::checks::extract::collect_transition_calls(&r.body);
    let mut transitions_covered = 0;
    for t in &transitions {
        if covered.contains(&format!("transition {}", t.target_state)) {
            transitions_covered += 1;
        } else {
            uncovered.push(format!("状态跃迁 {} 未被测试覆盖", t.target_state));
        }
    }

    let db_calls: Vec<String> = crate::checks::extract::collect_db_calls(&r.body)
        .iter()
        .map(|w| format!("db.{}.{}()", w.entity, w.method))
        .collect();

    let risks = cov.map(|c| c.gaps).unwrap_or_default();

    Some(ImplView {
        rule: r.name.clone(),
        intent: r.intent.clone(),
        params: r
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect(),
        body_summary: summarize_body(r),
        db_calls,
        transitions: transitions.iter().map(|t| t.target_state.clone()).collect(),
        requires_covered,
        requires_total: r.contract.requires.len(),
        transitions_covered,
        transitions_total: transitions.len(),
        uncovered,
        risks,
    })
}

/// 实现的语句摘要。
fn summarize_body(r: &HirRule) -> Vec<String> {
    let mut out = Vec::new();
    for s in &r.body {
        let line = match s {
            crate::expr::Stmt::Let { name, ty, .. } => match ty {
                Some(t) => format!("let {}: {}", name, t),
                None => format!("let {}", name),
            },
            crate::expr::Stmt::Expr { .. } => "表达式语句".to_string(),
            crate::expr::Stmt::Return { .. } => "return".to_string(),
            crate::expr::Stmt::Raise { .. } => "raise".to_string(),
            crate::expr::Stmt::Transaction { body, .. } => {
                format!("transaction（{} 条语句）", body.len())
            }
            crate::expr::Stmt::While { body, .. } => {
                format!("while（{} 条语句）", body.len())
            }
            crate::expr::Stmt::For { var, body, .. } => {
                format!("for {}（{} 条语句）", var, body.len())
            }
            crate::expr::Stmt::Break { .. } => "break".to_string(),
            crate::expr::Stmt::Continue { .. } => "continue".to_string(),
            crate::expr::Stmt::Assign { name, .. } => format!("{} = ...", name),
        };
        out.push(line);
    }
    out
}

/// 输出实现/证据视图（Markdown）。
pub fn impl_markdown(views: &[ImplView]) -> String {
    let mut out = String::new();
    out.push_str("# 实现与证据视图\n\n");
    for v in views {
        out.push_str(&format!("## rule {}\n\n", v.rule));
        if let Some(i) = &v.intent {
            out.push_str(&format!("- **意图**：{}\n", i));
        }
        let ps: Vec<String> = v
            .params
            .iter()
            .map(|(n, t)| format!("{}: {}", n, t))
            .collect();
        out.push_str(&format!("- **参数**：{}\n", ps.join(", ")));
        out.push_str("\n### 实现要点\n\n");
        for b in &v.body_summary {
            out.push_str(&format!("- {}\n", b));
        }
        out.push_str("\n### 触达的数据\n\n");
        for c in &v.db_calls {
            out.push_str(&format!("- `{}`\n", c));
        }
        if !v.transitions.is_empty() {
            out.push_str("\n### 状态跃迁\n\n");
            for t in &v.transitions {
                out.push_str(&format!("- `{}`\n", t));
            }
        }
        out.push_str("\n### 证据\n\n");
        out.push_str(&format!(
            "- requires 覆盖：{}/{}\n- 跃迁覆盖：{}/{}\n",
            v.requires_covered, v.requires_total, v.transitions_covered, v.transitions_total
        ));
        for u in &v.uncovered {
            out.push_str(&format!("- ⚠ {}\n", u));
        }
        for r in &v.risks {
            out.push_str(&format!("- ⚠ {}\n", r));
        }
        out.push('\n');
    }
    out
}

/// 变更影响分析结果。
#[derive(Debug, Clone)]
pub struct Impact {
    pub changed: String,
    pub affected: Vec<String>,
    pub details: Vec<String>,
}

/// 哪些 rule 依赖给定的实体/状态/类型。
///
/// `changed` 可以是实体名（`Sku`）、状态名或类型名。
pub fn impact_of(hir: &HirProgram, changed: &str) -> Impact {
    let mut affected: Vec<String> = Vec::new();
    let mut details: Vec<String> = Vec::new();
    for r in &hir.rules {
        let mut reasons: Vec<String> = Vec::new();
        // context 读取
        for c in &r.context {
            if c.entity.as_deref() == Some(changed) {
                reasons.push(format!("读取 db.{}", changed));
            }
        }
        // 写操作
        for w in crate::checks::extract::collect_db_calls(&r.body) {
            if w.entity == changed {
                reasons.push(format!("写入 db.{}", changed));
            }
        }
        // 状态跃迁
        for t in crate::checks::extract::collect_transition_calls(&r.body) {
            let base = t.target_state.split('.').next().unwrap_or("");
            if base == changed {
                reasons.push(format!("状态跃迁 {}", t.target_state));
            }
        }
        // 类型引用
        for p in &r.params {
            if p.ty == changed {
                reasons.push(format!("参数 {}: {}", p.name, changed));
            }
        }
        if !reasons.is_empty() {
            affected.push(r.name.clone());
            details.push(format!("{} ← {}", r.name, reasons.join("、")));
        }
    }
    Impact {
        changed: changed.to_string(),
        affected,
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::build_hir;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn hir(src: &str) -> HirProgram {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        build_hir(&ast)
    }

    const SRC: &str = r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema { Sku { id: SkuId; qty: Qty; } }
state S { A; B; transitions { A -> B; } }
rule R(sku_id: SkuId, qty: Qty): Result<Int, String> {
  intent { "做一件事" }
  context { sku_before = db.Sku.get(sku_id); }
  contract {
    requires(qty >= 1);
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies sku_after.qty == sku_before.qty - qty);
  }
  effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
  impl @ai { db.Sku.set_qty(id: sku_id, qty: qty); transition(cur, S.B, expected_version: v); }
}
"#;

    #[test]
    fn arch_view_collects_contract_parts() {
        let h = hir(SRC);
        let v = arch_view(&h, "R").expect("应生成视图");
        assert_eq!(v.intent.as_deref(), Some("做一件事"));
        assert_eq!(v.requires.len(), 1);
        assert_eq!(v.checks.len(), 1);
        assert_eq!(v.ensures.len(), 1);
        assert_eq!(v.effects.len(), 2);
        assert!(v.signature.contains("sku_id"));
    }

    #[test]
    fn arch_markdown_contains_mermaid_state_diagram() {
        let h = hir(SRC);
        let v = arch_view(&h, "R").unwrap();
        let md = arch_markdown(&[v]);
        assert!(md.contains("```mermaid"), "{}", md);
        assert!(md.contains("stateDiagram-v2"), "{}", md);
        assert!(md.contains("A --> B"), "{}", md);
    }

    #[test]
    fn arch_markdown_contains_no_implementation_body() {
        let h = hir(SRC);
        let v = arch_view(&h, "R").unwrap();
        let md = arch_markdown(&[v]);
        // 架构视图不给实现代码
        assert!(!md.contains("set_qty(id: sku_id"), "{}", md);
    }

    #[test]
    fn impl_view_reports_evidence() {
        let h = hir(SRC);
        let mut covered = std::collections::HashSet::new();
        covered.insert("requires qty >= 1".to_string());
        let v = impl_view(&h, "R", &covered).expect("应生成视图");
        assert_eq!(v.requires_total, 1);
        assert_eq!(v.requires_covered, 1);
        assert!(v.db_calls.iter().any(|c| c.contains("db.Sku")));
    }

    #[test]
    fn impl_view_marks_uncovered_contracts() {
        let h = hir(SRC);
        let v = impl_view(&h, "R", &std::collections::HashSet::new()).unwrap();
        assert_eq!(v.requires_covered, 0);
        assert!(!v.uncovered.is_empty());
    }

    #[test]
    fn impl_markdown_is_deterministic() {
        let h = hir(SRC);
        let a = impl_markdown(&[impl_view(&h, "R", &std::collections::HashSet::new()).unwrap()]);
        let b = impl_markdown(&[impl_view(&h, "R", &std::collections::HashSet::new()).unwrap()]);
        assert_eq!(a, b);
    }

    #[test]
    fn impact_lists_rules_depending_on_entity() {
        let h = hir(SRC);
        let imp = impact_of(&h, "Sku");
        assert!(
            imp.affected.contains(&"R".to_string()),
            "{:?}",
            imp.affected
        );
    }

    #[test]
    fn impact_of_unknown_name_is_empty() {
        let h = hir(SRC);
        let imp = impact_of(&h, "Nothing");
        assert!(imp.affected.is_empty());
    }

    #[test]
    fn impact_reports_type_dependency() {
        let h = hir(SRC);
        let imp = impact_of(&h, "SkuId");
        assert!(
            imp.affected.contains(&"R".to_string()),
            "{:?}",
            imp.affected
        );
    }

    #[test]
    fn arch_markdown_is_deterministic() {
        let h = hir(SRC);
        let a = arch_markdown(&[arch_view(&h, "R").unwrap()]);
        let b = arch_markdown(&[arch_view(&h, "R").unwrap()]);
        assert_eq!(a, b);
    }
}
