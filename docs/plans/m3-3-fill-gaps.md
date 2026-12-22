# 按覆盖率缺口自动补测（M3-3）与 README 更新

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `hengc coverage` 报出的 `uncovered` 缺口清单变成**自动补测**——`hengc spec test --fill <已有测试文件>` 只生成缺口对应的测试，不重复已覆盖的。这是「AI 按缺口清单写用例」的机械化版本。同时补 README 的 `--db postgres` 用法。

**Architecture:** `spectest` 增加 `generate_tests_for_missing(hir, covered)`——复用现有 requires 越界测试与跃迁测试的生成逻辑，只输出未被覆盖的标记。`coverage --tests` 支持目录（聚合目录下所有 `.rs` 的标记）。CLI 加 `spec test --fill <路径>`。

**Tech Stack:** Rust 1.98；无新依赖。

**Spec:** `Heng 语言总体设计.md` §3.7（Spec-to-Test）、M3-2 的覆盖率（`uncovered` 清单）

---

## Global Constraints

- 不新增第三方依赖。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 既有 `henge spec test`（无 `--fill`）行为不变。
- 提交信息用 Conventional Commits。

## Review Focus

1. **`--fill` 只补缺口**：已覆盖的标记不出现在生成的测试里。
2. **`--fill` 生成完必须能跑通 `cargo test`**。
3. **补完之后覆盖率报告变成 100%**（覆盖率闭合）。
4. **`--fill` 幂等**：对同一个文件再跑一次 `--fill`，不生成任何新测试。
5. **`coverage --tests` 与 `--fill` 对「已覆盖」的判定一致**（同一套 `covered_marks`）。

---

### Task 1: `generate_tests_for_missing`

**Files:**
- Modify: `crates/hengc/src/spectest.rs`

**Interfaces:**
- Produces:
  - `pub fn generate_tests_for_missing(hir: &HirProgram, covered: &std::collections::HashSet<String>) -> String`
  - 输出：`use heng_app::app::*;` + `make_backend` 前导 + **只**包含未覆盖标记的测试（requires 越界用例 / 跃迁用例）。
  - 若没有缺口，返回仅含前导的空测试文件（无 `#[test]`）。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/spectest.rs` 的测试模块追加：

```rust
    #[test]
    fn missing_tests_only_cover_uncovered_marks() {
        let h = hir(
            "type Qty = Int(min: 0);
             rule R(q: Qty) { contract { requires(q >= 1); } impl @ai {} }",
        );
        let mut covered = std::collections::HashSet::new();
        covered.insert("requires q >= 1".to_string());
        let code = generate_tests_for_missing(&h, &covered);
        assert!(!code.contains("requires_rejects_out_of_range"), "{}", code);
    }

    #[test]
    fn missing_tests_generated_when_uncovered() {
        let h = hir(
            "type Qty = Int(min: 0);
             rule R(q: Qty) { contract { requires(q >= 1); } impl @ai {} }",
        );
        let code = generate_tests_for_missing(&h, &std::collections::HashSet::new());
        assert!(code.contains("// hengc-contract: requires q >= 1"), "{}", code);
        assert!(code.contains("requires_rejects_out_of_range"), "{}", code);
    }

    #[test]
    fn missing_transition_tests_generated() {
        let h = hir(
            "state S { A; B; transitions { A -> B; } }
             rule R() { impl @ai { transition(cur, S.B, expected_version: v); } }",
        );
        let code = generate_tests_for_missing(&h, &std::collections::HashSet::new());
        assert!(code.contains("// hengc-contract: transition S.B"), "{}", code);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib spectest`
Expected: FAIL（`generate_tests_for_missing` 不存在）。

- [ ] **Step 3: 实现**

从 `tests_for_rule` 中抽出两个小子函数：
- `requires_test_block(hir, r, req) -> String`（现有 requires 越界用例）
- `transition_test_block(hir, r, st, to, from) -> String`（单条跃迁用例）

`generate_tests_for_missing`：
```rust
pub fn generate_tests_for_missing(
    hir: &HirProgram,
    covered: &std::collections::HashSet<String>,
) -> String {
    let mut out = prelude(); // use + make_backend
    for r in &hir.rules {
        for req in &r.contract.requires {
            if !covered.contains(&format!("requires {}", req.text)) {
                out.push_str(&requires_test_block(hir, r, req));
            }
        }
        for st in &hir.states {
            for (from, to) in &st.transitions {
                let mark = format!("transition {}::{}", st.name, to);
                // 与 coverage 的标记格式保持一致：`transition S.B`
                let mark2 = format!("transition {}.{}", st.name, to);
                let _ = mark;
                if !covered.contains(&mark2) {
                    out.push_str(&transition_test_block(hir, r, &st.name, from, to));
                }
            }
        }
    }
    out
}
```

**注意标记格式**：`spectest` 生成的是 `// hengc-contract: transition {state}::{to}`（早期实现），而 `covered_marks` 在 `coverage` 里的 mark 是什么？**先确认**（见 `spectest::contract_marks` 与 `coverage::compute_coverage`），**两处必须一致**。实现时以 `contract_marks` 的格式为准。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 按覆盖率缺口生成测试（generate_tests_for_missing）"
```

---

### Task 2: `coverage --tests` 支持目录 + `spec test --fill`

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Modify: `crates/hengc/src/coverage.rs`（如需）

**Interfaces:**
- `hengc coverage --tests <文件或目录>`：目录时读取其下所有 `.rs` 文本并合并。
- `hengc spec test --fill <文件或目录> [--out <目录>] <源文件>...`：
  1. 读已有的测试文件（或目录下所有 `.rs`）；
  2. `covered = coverage::covered_marks(...)`；
  3. `tests = spectest::generate_tests_for_missing(hir, &covered)`；
  4. 写到 `<out>/tests/spec_generated.rs`；
  5. 跑 `cargo test`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/tests/spec_test_cmd.rs` 追加（需要生成项目 + 已有测试文件）：

```rust
#[test]
fn spec_test_fill_only_generates_missing() {
    let dir = tmp_dir("fill");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let b = hengc()
        .args(["build", "--out", dir.to_str().unwrap(), src.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(b.status.success());

    // 一份「手写」测试文件：只覆盖了 requires 标记
    let partial = dir.join("tests/partial.rs");
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::write(&partial, "// hengc-contract: requires qty >= 1\n#[test]\nfn t() {}\n").unwrap();

    let o = hengc()
        .args([
            "spec", "test", "--fill", partial.to_str().unwrap(),
            "--out", dir.to_str().unwrap(), src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let generated = std::fs::read_to_string(dir.join("tests/spec_generated.rs")).unwrap();
    // 已覆盖的 requires 不应再生成
    assert!(!generated.contains("requires_rejects_out_of_range"), "{}", generated);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_test_cmd`
Expected: FAIL（`--fill` 未知选项）。

- [ ] **Step 3: 实现**

- `main.rs`：解析 `--fill <路径>`（复用 `tests_path` 字段或新增 `fill_path`）。
- `coverage --tests`：若路径是目录 → `collect_rs_files(dir)` 读全部 `.rs` 并合并。
- `run_spec_test`：若 `fill` 给了路径 → 读它 → `covered_marks` → `generate_tests_for_missing`；否则走原路径（`generate_spec_tests`）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: spec test --fill 按缺口补测"
```

---

### Task 3: 端到端闭合 + README

**Files:**
- Create: `crates/hengc/tests/spec_fill_e2e.rs`
- Modify: `README.md` / `README.en.md`（`--db postgres` 用法）

- [ ] **Step 1: 写端到端测试**

覆盖：build → 造部分覆盖的测试文件 → `spec test --fill` → `coverage --tests <目录>` 报 100% → 再跑 `--fill` 幂等（不再生成任何测试）。

- [ ] **Step 2: 更新 README**

在「SQLite 后端」一节后加「PostgreSQL 后端」：

```bash
# PostgreSQL 后端
hengc build --db postgres --out /tmp/heng-pg examples/valid_reserve_stock.heng
HENG_PG_URL="host=localhost port=5432 user=postgres password=postgres dbname=heng" \
  /tmp/heng-pg/target/debug/heng_app
```

并把命令表里 `--db memory|sqlite` 改为 `--db memory|sqlite|postgres`。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: --fill 补测端到端 + docs: README 补 PostgreSQL 用法"
```

---

## Self-Review

- **规范覆盖**：§3.7 Spec-to-Test → 缺口驱动的补测；M3-2 的 uncovered 清单被消费。
- **Review Focus 覆盖**：#1 只补缺口 → Task 1 测试；#2 能跑通 → Task 2/3 e2e；#3 闭合 → Task 3；#4 幂等 → Task 3；#5 判定一致 → 两处共用 `covered_marks`（Task 2 统一读入口）。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **比例**：3 个任务对应 3 个可独立验收的交付物。
