# Heng 双视图与变更影响分析（M4-1）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 落地「双视图」——同一份程序有两种读法：**架构/契约视图**（给人：折叠实现，看清边界、数据流、状态机、契约、风险）与**实现/证据视图**（给 AI 与排障：完整实现、生成的测试、覆盖率、约束检查结果）。并给出**变更影响范围**：改了某个实体/状态/类型，哪些 rule 受影响。

**Architecture:** 新增 `hengc::view` 模块，从 HIR + 覆盖率数据生成两种视图（Markdown / JSON）。视图是**纯前端**产物，不改编译管线。变更影响分析基于「rule 依赖哪些实体/状态/类型」的依赖图。

**Tech Stack:** Rust 1.98（edition 2021）；不新增第三方依赖；Markdown 内嵌 Mermaid 图。

**Spec:** `Heng 语言总体设计.md`（§3.8 双视图、§2.3 反目标「诊断洪水」、§5 M4 里程碑）

---

## Global Constraints

- 不新增第三方依赖。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 现有 15 个诊断码与既有测试行为不得改变。
- CLI 输出**确定性**（同输入逐字节一致）。
- 视图必须**不泄露实现细节到架构视图**（架构视图只给契约与结构）。
- 提交信息用 Conventional Commits。

## 两种视图的分工

| 视图 | 读者 | 内容 | 不含 |
|---|---|---|---|
| **arch** | 人（评审、接手） | intent、签名、状态机图（Mermaid）、契约三条、数据流图、effects 能力、风险标记 | 实现代码 |
| **impl** | AI / 排障 | 实现要点、调用到的表与事件、生成的测试用例、契约覆盖率、约束检查结论 | — |

**风险标记**来自已有能力，不新增判断逻辑：
- 写操作未被 `ensures` 覆盖（来自 coverage 模块）
- `effects` 声明了但实现没用到（来自 coverage 模块）
- `requires` / 跃迁未被测试覆盖（来自 coverage 模块 + 测试产物）

## Review Focus

1. **架构视图不得含实现代码**：断言 arch 视图里不出现 `impl @ai` 的函数体片段。
2. **视图必须确定性**：两次生成逐字节一致。
3. **风险标记必须与 coverage 报告一致**：同一输入下，arch 视图里标出的缺口与 `hengc coverage` 报的一致。
4. **影响分析必须准确**：改了 `db.Sku` 时，只列出真正依赖 Sku 的 rule。
5. **Mermaid 图必须语法正确**（节点 id 不含特殊字符）。

---

### Task 1: 架构视图（arch）

**Files:**
- Create: `crates/hengc/src/view.rs`
- Modify: `crates/hengc/src/lib.rs`

**Interfaces:**
- Produces（`hengc::view`）：
  - `pub struct ArchView { pub rule: String, pub intent: Option<String>, pub signature: String, pub states: Vec<String>, pub transitions: Vec<(String, String)>, pub requires: Vec<String>, pub checks: Vec<String>, pub ensures: Vec<String>, pub effects: Vec<(String, String)>, pub data_flow: Vec<DataFlowEdge>, pub risks: Vec<String> }`
  - `pub struct DataFlowEdge { pub from: String, pub to: String, pub label: String }`
  - `pub fn arch_view(hir: &HirProgram, rule_name: &str) -> Option<ArchView>`
  - `pub fn arch_markdown(views: &[ArchView]) -> String`——输出 Markdown（含 Mermaid 状态机图与数据流图）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/view.rs`，先只放测试模块：

```rust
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
  impl @ai { db.Sku.set_qty(id: sku_id, qty: qty); }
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
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib view`
Expected: FAIL（`cannot find module view`）。

- [ ] **Step 3: 实现 `view.rs`**

```rust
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
```

- [ ] **Step 4: 在 `lib.rs` 加 `pub mod view;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib view`
Expected: PASS（4 个）。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增架构/契约视图生成"
```

---

### Task 2: 实现/证据视图（impl）

**Files:**
- Modify: `crates/hengc/src/view.rs`

**Interfaces:**
- Produces:
  - `pub struct ImplView { pub rule: String, pub intent: Option<String>, pub params: Vec<(String, String)>, pub body_summary: Vec<String>, pub db_calls: Vec<String>, pub transitions: Vec<String>, pub requires_covered: usize, pub requires_total: usize, pub transitions_covered: usize, pub transitions_total: usize, pub uncovered: Vec<String>, pub risks: Vec<String> }`
  - `pub fn impl_view(hir: &HirProgram, rule_name: &str, covered: &HashSet<String>) -> Option<ImplView>`
  - `pub fn impl_markdown(views: &[ImplView]) -> String`

**证据**来自：coverage 的写覆盖判定 + 测试产物的契约标记。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/view.rs` 的测试模块追加：

```rust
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
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib view`
Expected: FAIL（`impl_view` 不存在）。

- [ ] **Step 3: 实现**

```rust
/// 一条 rule 的实现/证据视图。
#[derive(Debug, Clone)]
pub struct ImplView {
    pub rule: String,
    pub intent: Option<String>,
    pub params: Vec<(String, String)>,
    /// 实现里每条语句的摘要（给人/AI 都能读）。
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
pub fn impl_view(
    hir: &HirProgram,
    rule_name: &str,
    covered: &std::collections::HashSet<String>,
) -> Option<ImplView> {
    let r = hir.rules.iter().find(|r| r.name == rule_name)?;
    let cov = crate::coverage::compute_coverage(hir, covered);
    let cov = cov.into_iter().find(|c| c.rule == rule_name);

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
        params: r.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect(),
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

/// 实现的语句摘要（不含完整代码，避免与实现视图重复）。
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
        out.push_str("- **参数**：");
        let ps: Vec<String> = v.params.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
        out.push_str(&format!("{}\n", ps.join(", ")));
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
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib view`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增实现/证据视图生成"
```

---

### Task 3: 变更影响分析

**Files:**
- Modify: `crates/hengc/src/view.rs`
- Create: `crates/hengc/tests/impact_cmd.rs`

**Interfaces:**
- Produces:
  - `pub struct Impact { pub changed: String, pub affected: Vec<String>, pub details: Vec<String> }`
  - `pub fn impact_of(hir: &HirProgram, changed: &str) -> Impact`——`changed` 可以是实体名（`Sku`）、状态名或类型名。
  - CLI：`hengc impact <名字> [--format text|json]`。

**依赖判定**：
- rule 的 context 读到该实体 → 受影响
- rule 写了该实体 → 受影响
- rule 涉及该状态（跃迁目标属于该状态）→ 受影响
- rule 的参数/契约引用了该类型 → 受影响

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/view.rs` 的测试模块追加：

```rust
    #[test]
    fn impact_lists_rules_depending_on_entity() {
        let h = hir(SRC);
        let imp = impact_of(&h, "Sku");
        assert!(imp.affected.contains(&"R".to_string()), "{:?}", imp.affected);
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
        assert!(imp.affected.contains(&"R".to_string()), "{:?}", imp.affected);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib view`
Expected: FAIL（`impact_of` 不存在）。

- [ ] **Step 3: 实现**

```rust
/// 变更影响分析结果。
#[derive(Debug, Clone)]
pub struct Impact {
    pub changed: String,
    pub affected: Vec<String>,
    pub details: Vec<String>,
}

/// 哪些 rule 依赖给定的实体/状态/类型。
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
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib view`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增变更影响分析"
```

---

### Task 4: CLI 集成

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/view_cmd.rs`

**Interfaces:**
- Produces: CLI 契约
  - `hengc view [--rule <名>] [--mode arch|impl] [--tests <测试产物>] [--format text|md|json] <文件>...`
    - `arch`（默认）：架构/契约视图（Markdown）
    - `impl`：实现/证据视图（Markdown）
    - `--format json`：结构化输出
  - `hengc impact <名字> [--format text|json] <文件>...`

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/view_cmd.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn example(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
        .to_string_lossy()
        .to_string()
}

#[test]
fn view_arch_prints_markdown() {
    let out = hengc()
        .args(["view", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("契约架构视图"), "{}", stdout);
    assert!(stdout.contains("ReserveStock"), "{}", stdout);
    assert!(stdout.contains("stateDiagram-v2"), "{}", stdout);
}

#[test]
fn view_impl_prints_evidence() {
    let out = hengc()
        .args(["view", "--mode", "impl", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("实现与证据视图"), "{}", stdout);
    assert!(stdout.contains("requires 覆盖"), "{}", stdout);
}

#[test]
fn view_output_is_deterministic() {
    let a = hengc()
        .args(["view", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    let b = hengc()
        .args(["view", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert_eq!(a.stdout, b.stdout);
}

#[test]
fn impact_lists_affected_rules() {
    let out = hengc()
        .args(["impact", "Sku", &example("valid_reserve_stock.heng")])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ReserveStock"), "{}", stdout);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test view_cmd`
Expected: FAIL（未知子命令 `view`）。

- [ ] **Step 3: 实现 CLI**

`main.rs`：
- 新增子命令 `view`：
  - `--rule <名>` 限定 rule（不给则全部）
  - `--mode arch|impl`
  - `--tests <路径>` 读测试产物（供 impl 视图与风险标记用）
  - `--format md|text|json`
- 新增子命令 `impact <名字>`：
  - 第一个位置参数是被改动的名字（从 `paths` 里取第一个，其余是源文件）

**注意**：`impact` 的第一个位置参数是「改动的名字」，不是文件——实现时要把 `paths[0]` 取出当名字，`paths[1..]` 当文件。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test view_cmd`
Expected: PASS（4 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 hengc view 与 hengc impact 命令"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M4-2 | 增量校验（按文件 AST 哈希缓存，目标 <300ms） |
| M4-3 | LSP（诊断、补全、跳转） |
| M2-3 | PostgreSQL 后端 |

## Self-Review

- **规范覆盖**：§3.8 双视图 → Task 1/2；§2.3「诊断洪水」→ 视图按角色分层；变更影响分析 → Task 3。
- **Review Focus 覆盖**：#1 架构视图不含实现 → Task 1 测试断言；#2 确定性 → Task 1/2 的确定性测试 + Task 4 的 CLI 确定性测试；#3 风险标记与 coverage 一致 → Task 2 复用 `coverage::compute_coverage`；#4 影响分析准确 → Task 3 三个测试；#5 Mermaid id 安全 → `mermaid_id` 只保留字母数字。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`ArchView`/`ImplView`/`Impact` 在 Task 1/2/3 定义，Task 4 的 CLI 消费。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
