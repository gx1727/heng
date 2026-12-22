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
        risks: Vec::new(),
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
    fn arch_markdown_is_deterministic() {
        let h = hir(SRC);
        let a = arch_markdown(&[arch_view(&h, "R").unwrap()]);
        let b = arch_markdown(&[arch_view(&h, "R").unwrap()]);
        assert_eq!(a, b);
    }
}
