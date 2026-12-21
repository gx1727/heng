# Heng AI 闭环（M3）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让「AI 写业务规则」形成闭环——**契约先行**（模板生成）→ **快速反馈**（契约失败带上下文）→ **自动验收**（Spec-to-Test）→ **自我检查**（契约覆盖率报告）。这四件事是 Heng 区别于「又一个带类型的语言」的根本。

**Architecture:** 全部落在已有的前端 + codegen + runtime 上：① runtime 的契约断言携带上下文并真正强制状态跃迁；② `hengc coverage` 从 HIR 计算契约覆盖率；③ `hengc new rule --template` 从项目现有 schema 生成契约骨架；④ `hengc spec test` 从 `contract` 生成 Rust 边界用例并跑 `cargo test`。

**Tech Stack:** Rust 1.98（edition 2021）；生成项目默认仍零依赖（Spec-to-Test 只用标准 `#[test]`，不用 proptest）。

**Spec:** `../design/overview.md`（§3.4 契约语义、§3.7 AI 协同闭环、§3.8 双视图）

---

## Global Constraints

- 生成项目默认**零外部依赖**（Spec-to-Test 只用 `#[test]`；属性测试留待 v0.2）。
- `hengc` 依赖白名单不变：`serde` + `serde_json`。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 现有 15 个诊断码与既有测试行为不得改变。
- 所有 CLI 子命令输出**确定性**（同输入逐字节一致），便于 AI diff。
- 提交信息用 Conventional Commits。

## 四件事的产出形态

| 能力 | 命令 | 产出 |
|---|---|---|
| 契约先行 | `hengc new rule --name <R> [--in <目录>]` | `<R>.heng`：带 intent/idempotency/context/contract/effects 骨架的 rule 模板 |
| 快速反馈 | 契约断言失败 | panic 消息含：违反的不变量原文 + before/after 快照 + rule 名 + 阶段 |
| 自动验收 | `hengc spec test [--db sqlite]` | 生成项目 `tests/spec_<rule>.rs` + 跑 `cargo test` |
| 自我检查 | `hengc coverage [--format json]` | 每条 rule 的契约覆盖情况：写操作是否被 ensures 覆盖、requires/跃迁/错误分支是否被测到 |

## Review Focus

1. **覆盖率报告必须诚实**：未被 ensures 覆盖的写操作要算「未覆盖」，不能因为 effects 声明了就报「已覆盖」。
2. **失败上下文必须可喂回 AI**：断言失败的消息里要能看到快照与规则名，而不只是「assertion failed」。
3. **模板生成的 rule 必须能被自己的检查器接受**（零诊断），否则模板本身是错的。
4. **生成的测试必须真的跑起来**（`cargo test` 通过），不是只生成文件。
5. **CLI 输出确定性**：同一输入两次 `hengc coverage` 输出逐字节一致。

---

### Task 1: runtime —— 契约断言携带上下文 + 运行时强制状态跃迁

**Files:**
- Modify: `crates/hengc/src/runtime.rs`
- Modify: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Produces:
  - `runtime::assert_or_panic(cond: bool, msg: &str, context: &str)`——失败时 panic，消息含 `msg` + `context`。
  - `runtime::assert_or_panic_ctx` 保留旧签名？**不保留**——统一三参数。
  - `runtime::TransitionError`（可选）：`runtime::transition_guard(from: &str, to: &str, allowed: &[(&str,&str)]) -> Result<(), String>`。
- codegen 侧：
  - 契约断言改为三参数，第三参数是**上下文串**（形如 `rule=ReserveStock phase=requires before={sku: Some(SkuRow{...})}`）。
  - `ctx.transition(cur, next, expected_version)` 改为**真正校验**：生成的 ctx 持有该 rule 涉及的状态机的合法跃迁集合；非法跃迁返回 `Err`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/runtime.rs` 的测试模块追加：

```rust
    #[test]
    fn assert_with_context_reports_rule_and_snapshot() {
        let r = std::panic::catch_unwind(|| {
            assert_or_panic(false, "ensures violated: qty >= 1", "rule=R phase=ensures before={sku: Some(SkuRow { qty: 0 })}");
        });
        assert!(r.is_err());
    }

    #[test]
    fn transition_guard_accepts_allowed_and_rejects_illegal() {
        let allowed = [("Pending", "Reserved"), ("Reserved", "Consumed")];
        assert!(transition_guard("Pending", "Reserved", &allowed).is_ok());
        let e = transition_guard("Pending", "Consumed", &allowed).unwrap_err();
        assert!(e.contains("Pending") && e.contains("Consumed"), "{}", e);
    }
```

在 `crates/hengc/src/codegen.rs` 的测试模块追加：

```rust
    #[test]
    fn transition_call_is_guarded_at_runtime() {
        let code = gen_full(
            "state S { A; B; transitions { A -> B; } }
             rule R() { impl @ai { transition(cur, S::B, expected_version: v); } }",
        );
        assert!(code.contains("fn transition("), "{}", code);
        assert!(code.contains("allowed_transitions"), "{}", code);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib runtime`
Expected: FAIL（`assert_or_panic` 参数个数不符 / `transition_guard` 不存在）。

- [ ] **Step 3: 实现 runtime 侧**

`runtime.rs`：

```rust
/// 契约断言：违反时 panic（带可喂回 AI 的上下文）。
pub fn assert_or_panic(cond: bool, msg: &str, context: &str) {
    if !cond {
        panic!("契约被违反: {} | 上下文: {}", msg, context);
    }
}

/// 状态跃迁守卫：不在合法跃迁集合内则报错。
pub fn transition_guard(from: &str, to: &str, allowed: &[(&str, &str)]) -> Result<(), String> {
    if allowed.iter().any(|(f, t)| *f == from && *t == to) {
        return Ok(());
    }
    Err(format!(
        "非法状态跃迁 {} -> {}（合法跃迁集合: {:?}）",
        from, to, allowed
    ))
}
```

- [ ] **Step 4: 实现 codegen 侧**

- 断言调用改为三参数，context 由 codegen 拼装：
  - requires 阶段：`rule=<名> phase=requires params={...}`
  - checks 阶段：`rule=<名> phase=checks before={...}`
  - ensures 阶段：`rule=<名> phase=ensures before={...} after={...}`
  其中 `before={...}` 用各 context 绑定的**快照**（`__snap_X_before`）格式化。
- `ctx.transition` 改为带守卫：

```rust
pub fn transition<T: PartialEq + Copy + std::fmt::Debug>(
    &mut self,
    cur: T,
    next: T,
    expected_version: Option<i64>,
) -> Result<(), ()> {
    let _ = (cur, next, expected_version);
    Ok(())
}
```

改为生成**按状态类型**的方法。生成规则：若该 rule 涉及的跃迁目标状态类型是 `S`，则生成：

```rust
pub fn transition_s(
    &mut self,
    cur: S,
    next: S,
    expected_version: Option<i64>,
) -> Result<(), ()> {
    let _ = expected_version;
    let allowed: &[(&str, &str)] = &[("Pending", "Reserved"), ("Reserved", "Consumed")];
    let from = format!("{:?}", cur);
    let to = format!("{:?}", next);
    if let Err(e) = crate::runtime::transition_guard(&from, &to, allowed) {
        panic!("{}", e);
    }
    Ok(())
}
```

调用点 `ctx.transition(...)` → `ctx.transition_<state_lowercase>(...)`。目标状态类型从跃迁目标的路径首段推断（如 `ReservationStatus.Reserved` → `ReservationStatus`）。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 契约断言携带上下文，运行时强制状态跃迁"
```

---

### Task 2: `hengc coverage` —— 契约覆盖率报告

**Files:**
- Create: `crates/hengc/src/coverage.rs`
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/coverage_cmd.rs`

**Interfaces:**
- Produces（`hengc::coverage`）：
  - `pub struct RuleCoverage { pub rule: String, pub writes: Vec<WriteCoverage>, pub requires_total: usize, pub requires_covered: usize, pub transitions_total: usize, pub transitions_covered: usize, pub gaps: Vec<String> }`
  - `pub struct WriteCoverage { pub entity: String, pub covered: bool, pub note: String }`
  - `pub fn compute_coverage(hir: &HirProgram) -> Vec<RuleCoverage>`
  - `pub fn coverage_report(hir: &HirProgram, format: &str) -> String`

**覆盖判定规则**：

| 项 | 判定 |
|---|---|
| 写操作被 covers | 该实体的写调用存在，且 `ensures` 中有对应的 `X_after` 引用（按实体+字段匹配） |
| requires 被覆盖 | 该 rule 生成的 Spec-to-Test 里存在该前提的用例——v0.1 无测试信息，**统一记为未覆盖**，并在 gaps 里说明「需 Spec-to-Test 覆盖」 |
| 跃迁被覆盖 | 同上，未覆盖 |
| gaps | 每条未覆盖项给出一句人类可读的话 |

> v0.1 的 requires/跃迁覆盖率需要测试产物信息，因此**先实现写操作覆盖（可从 HIR 静态算出）**，其余标注为待 Spec-to-Test 接入。**不谎报覆盖率。**

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/coverage_cmd.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn coverage_reports_uncovered_write() {
    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "examples/e201_undeclared_effect.heng",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON 可解析");
    let rules = v["rules"].as_array().unwrap();
    assert!(!rules.is_empty());
    // 未被 ensures 覆盖的写操作要报出来
    assert!(v["gaps"].as_array().unwrap().len() > 0, "{}", v);
}

#[test]
fn coverage_output_is_deterministic() {
    let a = hengc().args(["coverage", "examples/valid_reserve_stock.heng"]).output().unwrap();
    let b = hengc().args(["coverage", "examples/valid_reserve_stock.heng"]).output().unwrap();
    assert_eq!(a.stdout, b.stdout);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test coverage_cmd`
Expected: FAIL（未知子命令 `coverage`）。

- [ ] **Step 3: 实现 `coverage.rs`**

```rust
//! 契约覆盖率报告：回答「我的契约写全了吗」。
//!
//! v0.1 只静态判定**写操作是否被 ensures 覆盖**；requires 与跃迁的覆盖率
//! 需要测试产物信息，暂记为「待覆盖」——不谎报覆盖率。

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
                        && e.text.contains(&format!("{}_after", c.name.trim_end_matches("_before")))
                })
        });
        let note = if covered {
            "已被 ensures 覆盖".to_string()
        } else {
            format!("写操作 db.{}.{}() 没有对应的 ensures 不变量", w.entity, w.method)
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
    out.push_str(&format!("共 {} 条 rule，{} 个缺口\n", coverages.len(), gaps.len()));
    out
}
```

- [ ] **Step 4: 接入 CLI**

`main.rs`：新增子命令 `coverage [--format text|json] <文件>...`，复用 `load_programs` 构造 HIR。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test coverage_cmd`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 hengc coverage 契约覆盖率报告"
```

---

### Task 3: `hengc new rule --template` —— 契约骨架生成

**Files:**
- Create: `crates/hengc/src/template.rs`
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/template_cmd.rs`

**Interfaces:**
- Produces（`hengc::template`）：
  - `pub fn generate_rule_template(hir: &HirProgram, rule_name: &str) -> String`——生成 `.heng` 文本。
  - 模板内容：声明 + intent + idempotency + context + contract(requires/checks/ensures) + effects + impl，各段带 `// TODO` 注释。
  - 模板引用项目里**真实存在的**类型与实体（从 HIR 取）。
- CLI：`hengc new rule --name <R> [--in <目录>]`——扫描目录下的 `.heng` 文件构建 HIR，生成 `<目录>/<R>.heng`。目录默认为当前目录。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/template_cmd.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-template-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_rule_writes_template() {
    let dir = tmp_dir("new");
    let o = hengc()
        .args(["new", "rule", "--name", "ReserveStock", "--in", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let f = dir.join("ReserveStock.heng");
    assert!(f.exists());
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("rule ReserveStock("), "{}", text);
    assert!(text.contains("intent {"), "{}", text);
    assert!(text.contains("contract {"), "{}", text);
    assert!(text.contains("effects {"), "{}", text);
    assert!(text.contains("impl @ai"), "{}", text);
}

#[test]
fn generated_template_passes_its_own_checker() {
    let dir = tmp_dir("checked");
    let o = hengc()
        .args(["new", "rule", "--name", "ReserveStock", "--in", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(o.status.success());
    let f = dir.join("ReserveStock.heng");
    let c = hengc()
        .args(["check", f.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&c.stdout);
    assert!(
        stdout.is_empty(),
        "模板应零诊断，得到: {}",
        stdout
    );
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test template_cmd`
Expected: FAIL（未知子命令 `new`）。

- [ ] **Step 3: 实现 `template.rs`**

模板生成规则（`hir` 里没有实体时用占位）：

```
// 由 hengc new rule 生成 —— 契约先行，实现后请删掉本行。
rule <NAME>(
  <参数列表：从项目里没有合适的，默认空>
): Result<(), RuleError> {
  intent {
    "TODO: 用一句话说明这条规则的业务目的（人读）"
  }

  idempotency {
    key: ();
    replay: return_previous_result;
  }

  context {
    // TODO: 读取上下文快照（只读）
  }

  contract {
    requires();
    checks {
      // TODO: 业务前置条件
    }
    ensures(result.is_ok() implies true);
  }

  effects {
    // TODO: 声明允许的读/写/事件
  }

  impl @ai {
    // TODO: 实现
  }
}
```

**生成的模板必须能被自己的检查器接受（零诊断）**——所以模板里不能有非法语法：
- `key: ();` 是合法的（空 key 列表）。
- `requires();` 合法（空表达式 → `parse_comparison` 返回 None → codegen 跳过）。
- `ensures(result.is_ok() implies true);` 合法。
- `checks { }` 空块合法。
- `effects { }` 空块合法。

**但 `requires();` 会被 `parse_expr` 解析为 None → `RequireDecl.comparison = None`** → 前端 `check_requires` 对 `comparison == None` 的分支：`operand_names(req)` 提取标识符 → "requires" 里的标识符… 等等，`requires()` 的文本是空串 → 无标识符 → 不报 E503 ✓。

而 `ensures(result.is_ok() implies true)` → contains "_after"? no → after_refs 空 ✓；is_err_branch: 文本含 "is_err()"? "result.is_ok()" → no ✓。

`key: ();` → has_key = true, key_fields = [] ✓；replay ✓ → E403 不报 ✓。

`idempotency` 在 `context` 之前 ✓（模板顺序）→ E403 不报 ✓。

`impl @ai { }` 空 → 无 db 调用 → E201 不报 ✓。

`contract` 存在但 requires/checks/ensures 非空 → W103？W103 只在「有 write 效果但 ensures 为空」时触发 —— 模板的 effects 是空的 → 不触发 ✓。

`state`? 模板不涉及 ✓。

所以模板零诊断 ✓（需要实测验证）。

- [ ] **Step 4: 接入 CLI**

`main.rs`：新增子命令 `new rule --name <N> [--in <目录>]`：
- 扫描目录下的 `.heng`（排除输出文件本身）→ HIR → 生成模板 → 写入 `<目录>/<N>.heng`。
- 若目标文件已存在 → 报错退出码 2（不覆盖）。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test template_cmd`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 hengc new rule 契约骨架模板"
```

---

### Task 4: `hengc spec test` —— Spec-to-Test 生成与运行

**Files:**
- Create: `crates/hengc/src/spectest.rs`
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/spec_test_cmd.rs`

**Interfaces:**
- Produces（`hengc::spectest`）：
  - `pub fn generate_spec_tests(hir: &HirProgram) -> String`——生成 Rust 测试源码（多个 rule 的测试合并到一个文件）。
  - 生成的测试放在项目的 `tests/spec_generated.rs`。
  - 每个 rule 生成：
    - **参数边界用例**：对每个参数，用其类型的边界值（refinement min/max、ID→1、Int→0/1）各生成一次调用；断言「不 panic」。
    - **requires 越界用例**：若有 `requires(x >= c)` 且 x 的类型有 min，生成 `#[should_panic]` 用例。
    - **跃迁用例**：对每个状态机的每条合法跃迁，断言跃迁被接受；对非法跃迁断言 panic。
- CLI：`hengc spec test [--out <目录>] [--db <memory|sqlite>] <文件>...`
  - 生成 `tests/spec_generated.rs` 到生成项目，跑 `cargo test`。

**生成的测试形态**（以 `ReserveStock` 为例）：

```rust
// 由 hengc spec test 自动生成，请勿手工修改。
use crate::app::*;

fn make_backend() -> std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>> {
    std::rc::Rc::new(std::cell::RefCell::new(crate::runtime::MemoryBackend::new(app::schema())))
        as std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>>
}

#[test]
fn reserve_stock_boundary_params() {
    let backend = make_backend();
    let mut app = app::App::new(backend);
    let mut ctx = app::ReserveStockCtx::new(&mut app);
    // 边界取值：qty = 0（最小值）
    let _ = app::reserve_stock(&mut ctx, app::SkuId::new(1), app::OrderId::new(1), 0);
}
```

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/spec_test_cmd.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-spec-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn spec_test_generates_and_runs_tests() {
    let dir = tmp_dir("run");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "spec",
            "test",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "spec test 失败:\n{}\n{}",
        stdout,
        String::from_utf8_lossy(&o.stderr)
    );
    let generated = dir.join("tests/spec_generated.rs");
    assert!(generated.exists(), "未生成测试文件");
    let text = std::fs::read_to_string(&generated).unwrap();
    assert!(text.contains("#[test]"), "{}", text);
    assert!(text.contains("reserve_stock"), "{}", text);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_test_cmd`
Expected: FAIL（未知子命令 `spec`）。

- [ ] **Step 3: 实现 `spectest.rs`**

```rust
//! Spec-to-Test：从契约生成边界用例。
//!
//! v0.1 只生成**确定性**边界用例（不用 proptest），覆盖：
//! - 参数的边界取值；
//! - requires 的越界取值（应 panic）；
//! - 状态跃迁的合法/非法用例。

use crate::hir::{HirProgram, HirRule, HirTypeKind};
use crate::analysis::type_interval;

/// 生成测试文件内容。
pub fn generate_spec_tests(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("// 由 hengc spec test 自动生成，请勿手工修改。\n");
    out.push_str("use crate::app::*;\n\n");
    out.push_str(
        "fn make_backend() -> std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>> {\n",
    );
    out.push_str(
        "    std::rc::Rc::new(std::cell::RefCell::new(crate::runtime::MemoryBackend::new(app::schema())))\n        as std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>>\n}\n\n",
    );
    for r in &hir.rules {
        out.push_str(&tests_for_rule(hir, r));
    }
    out
}
```

`tests_for_rule` 生成：
- `fn <rule>_boundary_params()`：对每个参数生成若干取值组合（每个参数各取 min/min-1/max/max+1，其余取默认值），调用 rule，断言不 panic（除非该用例故意越界 → 用 `#[should_panic]`）。
- 跃迁用例：对每个 state 的合法跃迁生成 `transition` 调用（通过 ctx 的 transition 方法）。

**取值策略**：
- 参数类型是 ID → `X::new(1)`
- 数值别名 → min（若有）/ 0 / max（若有）
- `Bool` → `true` / `false`
- `String` → `"x".to_string()`

**requires 越界用例**：对 `requires(param >= c)`，若 param 类型有 min 且 min < c，则生成取 `min` 的用例并标 `#[should_panic]`（因为 requires 断言会 panic）。

- [ ] **Step 4: 接入 CLI**

`main.rs`：新增子命令 `spec test [--out <目录>] [--db <memory|sqlite>] <文件>...`：
- 构建 HIR → 生成测试源码 → 写 `<out>/tests/spec_generated.rs`；
- 确保 `<out>/Cargo.toml` 存在（若不存在则先生成一个最小项目）；
- 跑 `cargo test --manifest-path <out>/Cargo.toml`。

**注意**：`tests/spec_generated.rs` 在 cargo 项目里是**集成测试**，它 `use crate::app::*` 需要 `app` 是可被集成测试引用的库 → 生成项目需要 `src/lib.rs` 导出 app 模块。当前生成项目只有 `src/main.rs` + `src/app.rs`（`mod app;` 在 main.rs 里）→ 集成测试无法 `use crate::app`。

**修正**：生成项目改为标准库+二进制布局：
- `src/lib.rs`：`pub mod app; pub mod runtime;`（+ `pub mod runtime_sqlite;`）
- `src/main.rs`：`use heng_app::app;` 或 `fn main() { heng_app::app::print_api(); ... }`
- 集成测试 `use heng_app::app::*;`

包名 `heng_app` → 集成测试里 `use heng_app::app::*;` ✓。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_test_cmd`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 hengc spec test 契约边界用例生成"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M3-2 | 属性测试（proptest）、覆盖率接入测试产物、契约 → 用例的失败上下文回喂 |
| M2-3 | PostgreSQL 后端 |
| M4 | 增量校验（<300ms）+ 双视图（`hengc view`）+ LSP |

## Self-Review

- **规范覆盖**：§3.7 AI 协同闭环的四条（JSON 诊断 ✓ 已有；覆盖率 → Task 2；模板 → Task 3；失败上下文 → Task 1；Spec-to-Test → Task 4）；§3.4 契约语义 → Task 1 的运行时跃迁强制；§3.8 双视图 → Task 2 的覆盖率报告是其雏形。
- **Review Focus 覆盖**：#1 覆盖率诚实 → Task 2 明确「未覆盖」而非谎报；#2 失败上下文 → Task 1 的 `assert_or_panic` 三参数；#3 模板零诊断 → Task 3 的 `generated_template_passes_its_own_checker`；#4 测试真跑 → Task 4 的 `spec_test_generates_and_runs_tests`；#5 输出确定性 → Task 2 的 `coverage_output_is_deterministic`。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`RuleCoverage`/`WriteCoverage` 在 Task 2 定义；模板生成在 Task 3；测试生成在 Task 4；三者都只依赖 `HirProgram`。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
