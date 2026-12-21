# Heng 契约覆盖率闭环与属性测试（M3-2）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 `hengc coverage` 说真话——**requires 与状态跃迁的覆盖率由真实测试产物算出**，而不是「待覆盖」；并补上 requires 阶段失败时的参数上下文。

**Architecture:** Spec-to-Test 生成的测试文件里**带上契约标记**（每条 requires / 跃迁一个可被 grep 的标记），`hengc coverage` 读取该文件与契约比对，算出「哪条前提被测到、哪条没测到」。同时把属性测试（proptest）作为**可选**依赖引入，默认仍零依赖。

**Tech Stack:** Rust 1.98（edition 2021）；默认生成项目零依赖；`--db sqlite` 引入 `rusqlite`；属性测试作为 `--features proptest` 的可选 dev-dependency。

**Spec:** `Heng 语言总体设计.md`（§3.7 AI 协同闭环：Spec-to-Test + 契约覆盖率）

---

## Global Constraints

- 生成项目默认**零外部依赖**；`--db sqlite` 加 `rusqlite`；属性测试走 `--features proptest`（可选，默认关闭）。
- `hengc` 自身依赖白名单不变：`serde` + `serde_json`。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 现有 15 个诊断码与既有测试行为不得改变。
- CLI 输出**确定性**（同输入逐字节一致）。
- 提交信息用 Conventional Commits。

## 覆盖率怎么变成「真话」

v0.1 的做法（不引入测试框架依赖）：

1. Spec-to-Test 生成的每个用例带**契约标记注释**，形如：
   ```rust
   // hengc-contract: requires qty >= 1
   #[test]
   fn reserve_stock_requires_rejects_out_of_range() { ... }
   ```
2. `hengc coverage` 扫描生成项目的 `tests/spec_generated.rs`，收集被覆盖的契约标记。
3. 覆盖率报告把每条 requires / 跃迁标为「已覆盖 / 未覆盖」，并给出未覆盖项的清单。

这样覆盖率**来自真实产物**（生成的测试文件），不是猜测；且不引入任何测试框架依赖。

**属性测试（proptest）** 作为可选增强：`--features proptest` 时额外生成属性测试（对 ensures 不变量做随机输入），默认不启用（保持零依赖）。

---

## Review Focus

1. **覆盖率必须来自真实产物**：报告里「已覆盖」的项，必须能在生成的测试文件里 grep 到对应标记。
2. **未覆盖的项必须报出来**，且给出可执行的下一步（「补一个用例」）。
3. **requires 失败时的上下文要含参数值**（当前只有 rule/phase）。
4. **默认构建仍然零依赖**（加 proptest 特性前后都一样）。
5. **报告确定性**：同一输入两次输出逐字节一致。

---

### Task 1: Spec-to-Test 带契约标记

**Files:**
- Modify: `crates/hengc/src/spectest.rs`
- Create: `crates/hengc/tests/spec_marks.rs`

**Interfaces:**
- Produces:
  - `pub fn contract_marks(hir: &HirProgram) -> Vec<String>`——所有契约标记（`requires <原文>` / `transition <状态> <from> -> <to>`）。
  - 生成的测试文件里，每个用例前输出 `// hengc-contract: <标记>`。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/spec_marks.rs`：

```rust
use std::path::Path;

use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;
use hengc::spectest::{contract_marks, generate_spec_tests};

fn parse(src: &str) -> hengc::ast::ProgramAst {
    Parser::new(Lexer::new(src).tokenize()).parse_program()
}

#[test]
fn generated_tests_carry_contract_marks() {
    let src = "type Qty = Int;
                rule R(qty: Qty) {
                  contract { requires(qty >= 1); }
                  impl @ai { }
                }";
    let hir = build_hir(&parse(src));
    let code = generate_spec_tests(&hir);
    assert!(
        code.contains("// hengc-contract: requires qty >= 1"),
        "{}",
        code
    );
}

#[test]
fn marks_are_listed_for_coverage() {
    let src = "type Qty = Int;
                rule R(qty: Qty) {
                  contract { requires(qty >= 1); }
                  impl @ai { }
                }";
    let hir = build_hir(&parse(src));
    let marks = contract_marks(&hir);
    assert!(marks.iter().any(|m| m == "requires qty >= 1"), "{:?}", marks);
}

#[test]
fn transition_marks_are_listed() {
    let src = "state S { A; B; transitions { A -> B; } }
                rule R() { impl @ai { transition(cur, S::B, expected_version: v); } }";
    let hir = build_hir(&parse(src));
    let marks = contract_marks(&hir);
    assert!(
        marks.iter().any(|m| m.contains("transition") && m.contains("S")),
        "{:?}",
        marks
    );
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_marks`
Expected: FAIL（`contract_marks` 不存在）。

- [ ] **Step 3: 实现契约标记**

在 `crates/hengc/src/spectest.rs` 中：

```rust
/// 列出全部契约标记（覆盖率报告用它与测试产物比对）。
pub fn contract_marks(hir: &HirProgram) -> Vec<String> {
    let mut out = Vec::new();
    for r in &hir.rules {
        for req in &r.contract.requires {
            out.push(format!("requires {}", req.text));
        }
        for t in crate::checks::extract::collect_transition_calls(&r.body) {
            out.push(format!("transition {}", t.target_state));
        }
    }
    out
}
```

并在生成的测试里插入标记：

- `requires` 越界用例前：`// hengc-contract: requires <原文>`
- 跃迁用例前：`// hengc-contract: transition <目标状态>`

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_marks`
Expected: PASS（3 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: Spec-to-Test 生成带契约标记的用例"
```

---

### Task 2: `hengc coverage` 接入真实测试产物

**Files:**
- Modify: `crates/hengc/src/coverage.rs`
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/coverage_marks.rs`

**Interfaces:**
- Produces:
  - `pub fn covered_marks(test_source: &str) -> HashSet<String>`——从测试源码里提取 `// hengc-contract: <标记>`。
  - `coverage::compute_coverage(hir, covered: &HashSet<String>) -> Vec<RuleCoverage>`——第二个参数是被覆盖的标记集合。
  - `RuleCoverage` 增加 `requires_covered: usize`、`transitions_covered: usize`、`uncovered: Vec<String>`。
  - CLI：`hengc coverage [--tests <测试文件路径>] <文件>...`——给了 `--tests` 就按真实产物算覆盖率；没给就退回「静态可判定部分 + 明确标注未覆盖」。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/coverage_marks.rs`：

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
fn coverage_counts_covered_requires_from_test_artifact() {
    let dir = std::env::temp_dir().join("hengc-cov-marks");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tests = dir.join("spec_generated.rs");
    std::fs::write(
        &tests,
        "// hengc-contract: requires qty >= 1\n#[test]\nfn t() {}\n",
    )
    .unwrap();

    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "--tests",
            tests.to_str().unwrap(),
            &example("valid_reserve_stock.heng"),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rule = &v["rules"][0];
    assert_eq!(rule["requires_total"], 1);
    assert_eq!(rule["requires_covered"], 1, "{}", v);
    assert_eq!(rule["uncovered"].as_array().unwrap().len(), 0, "{}", v);
}

#[test]
fn coverage_reports_uncovered_requires() {
    let dir = std::env::temp_dir().join("hengc-cov-marks2");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tests = dir.join("spec_generated.rs");
    std::fs::write(&tests, "// 没有任何契约标记\n").unwrap();

    let out = hengc()
        .args([
            "coverage",
            "--format",
            "json",
            "--tests",
            tests.to_str().unwrap(),
            &example("valid_reserve_stock.heng"),
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rule = &v["rules"][0];
    assert_eq!(rule["requires_covered"], 0, "{}", v);
    assert!(!rule["uncovered"].as_array().unwrap().is_empty(), "{}", v);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test coverage_marks`
Expected: FAIL（`--tests` 选项未知 / 字段缺失）。

- [ ] **Step 3: 实现覆盖率接入**

`coverage.rs`：

```rust
/// 从测试源码里提取被覆盖的契约标记。
pub fn covered_marks(test_source: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for line in test_source.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("// hengc-contract:") {
            out.insert(rest.trim().to_string());
        }
    }
    out
}
```

`compute_coverage(hir, covered)`：

- requires：`mark = format!("requires {}", req.text)`；`covered.contains(&mark)` → requires_covered++；否则进 `uncovered`。
- 跃迁：`mark = format!("transition {}", target_state)`；同上。
- 写操作覆盖判定不变（静态可判定）。
- `gaps` 里保留写操作缺口；`uncovered` 单独列出未被测试覆盖的契约项。

CLI：`--tests <路径>` 读文件 → `covered_marks` → 传入；没有 `--tests` 时用空集合（全部标为未覆盖，并提示「用 --tests 提供测试产物以获得真实覆盖率」）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test coverage_marks`
Expected: PASS（2 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 契约覆盖率接入真实测试产物"
```

---

### Task 3: requires 阶段失败时带上参数值

**Files:**
- Modify: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Produces: requires 断言的上下文里带上参数值，形如
  `format!("rule=R phase=requires params={:?}", (&qty, &sku_id))`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/codegen.rs` 的测试模块追加：

```rust
    #[test]
    fn requires_context_includes_param_values() {
        let code = gen_full(
            "type Qty = Int;
             rule R(qty: Qty) {
               contract { requires(qty >= 1); }
               impl @ai { return Ok(qty); }
             }",
        );
        assert!(code.contains("params={:?}"), "{}", code);
        assert!(code.contains("&qty"), "{}", code);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib codegen`
Expected: FAIL（requires 上下文里没有 params）。

- [ ] **Step 3: 实现**

`ctx_context` 增加参数列表参数：

```rust
fn ctx_context(r: &HirRule, phase: &str, params: &[String], snapshots: &[String]) -> String {
    let head = format!("rule={} phase={}", r.name, phase).replace('"', "'");
    if !params.is_empty() {
        let items: Vec<String> = params.iter().map(|p| format!("&{}", p)).collect();
        return format!(
            "format!(\\"{} params={{:?}}\\", ({}))",
            head,
            items.join(", ")
        );
    }
    if snapshots.is_empty() {
        return format!("format!(\\"{}\\")", head);
    }
    let items: Vec<String> = snapshots.iter().map(|s| format!("&__snap_{}", s)).collect();
    format!("format!(\\"{} before={{:?}}\\", ({}))", head, items.join(", "))
}
```

调用点：
- requires：`ctx_context(r, "requires", &param_names(r), &[])`
- checks / ensures：`ctx_context(r, phase, &[], &snapshot_names(r))`

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: requires 断言上下文带上参数值"
```

---

### Task 4: 属性测试（可选特性）

**Files:**
- Modify: `crates/hengc/src/spectest.rs`
- Modify: `crates/hengc/src/main.rs`

**Interfaces:**
- Produces:
  - `hengc spec test --features proptest`：生成的测试里额外包含属性测试（对 ensures 不变量做随机输入）。
  - 生成项目的 `Cargo.toml` 在开启该特性时加 `[dev-dependencies] proptest = "1"`，并在 `[features] proptest = ["dep:proptest"]`。
  - 默认（不开特性）行为完全不变（零依赖）。

**属性测试形态**（对每个带 ensures 的 rule）：

```rust
#[cfg(feature = "proptest")]
proptest! {
    #[test]
    fn reserve_stock_property(
        qty in 1i64..1000,
    ) {
        let backend = make_backend();
        let mut app = heng_app::app::App::new(backend);
        /* seed */
        let mut ctx = heng_app::app::ReserveStockCtx::new(&mut app);
        let _ = heng_app::app::reserve_stock(&mut ctx, SkuId::new(1), OrderId::new(1), qty as i64);
    }
}
```

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/spectest.rs` 的测试模块追加：

```rust
    #[test]
    fn property_tests_are_optional() {
        let h = hir("type Qty = Int; rule R(qty: Qty) { impl @ai { } }");
        assert!(!generate_spec_tests(&h).contains("proptest!"));
        assert!(generate_spec_tests_with_props(&h).contains("proptest!"));
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib spectest`
Expected: FAIL（`generate_spec_tests_with_props` 不存在）。

- [ ] **Step 3: 实现**

- `generate_spec_tests(hir)` = `generate_spec_tests_inner(hir, false)`
- `generate_spec_tests_with_props(hir)` = `generate_spec_tests_inner(hir, true)`
- 内层在开启属性测试时，为每条带 ensures 的 rule 追加上面的 `proptest!` 块。

CLI：`hengc spec test --features proptest`：
- 生成的 Cargo.toml 加 `[features]\nproptest = ["dep:proptest"]\n[dev-dependencies]\nproptest = "1"`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 可选属性测试支持"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M2-3 | PostgreSQL 后端 |
| M4 | 增量校验（<300ms）+ 双视图（`hengc view`）+ LSP |

## Self-Review

- **规范覆盖**：§3.7 的「Spec-to-Test + 契约覆盖率 + 失败上下文回喂」三条 → Task 1/2（覆盖率接真实产物）、Task 3（requires 参数上下文）。
- **Review Focus 覆盖**：#1 覆盖率来自真实产物 → Task 2 读测试文件；#2 未覆盖项报出 → `uncovered` 列表；#3 requires 参数上下文 → Task 3；#4 默认零依赖 → Task 4 只在显式开启时加依赖；#5 确定性 → 标记集合是 HashSet，但输出按契约顺序遍历 → 确定 ✓。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`contract_marks` / `covered_marks` 在 Task 1/2 定义并被 CLI 消费；`ctx_context` 的签名在 Task 3 变更，Task 1/2 不依赖它。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
