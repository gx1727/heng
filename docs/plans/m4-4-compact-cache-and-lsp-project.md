# Heng 紧凑缓存与 LSP 项目索引（M4-4）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ① 用**手写二进制格式**替换 JSON 缓存（实测 726KB JSON 反序列化占缓存命中耗时的 60%）；② 让 LSP 有**项目索引**——诊断包含跨文件检查（E101/E501/E503），与 `hengc check` 完全一致。

**Architecture:** 新增 `hengc::cache_codec`（手写编解码，无新依赖）；`cache` 改用二进制 `.hgc` 文件。LSP 的 `Server` 增加「项目索引」：扫描 `rootUri` 下的 `.heng` 文件，内存里维护每文件事实，文档变更时重算跨文件检查并推送所有打开文档的诊断。

**Tech Stack:** Rust 1.98（edition 2021）；不新增依赖（std + serde_json 已有）。

**Spec:** `Heng 语言总体设计.md`（§3.7 AI 闭环、§3.8 双视图）、M4-2 的实测结论（缓存成本 ≈ 解析成本）

---

## Global Constraints

- 不新增第三方依赖。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 既有 15 个诊断码行为不变。
- 二进制格式必须有**版本号**，版本不符时丢弃缓存（不炸）。
- LSP 的**诊断必须与 `hengc check` 逐条一致**（含跨文件检查）。
- 提交信息用 Conventional Commits。

## Review Focus

1. **二进制编解码必须无损**：facts 往返后与原始完全相等（由 `PartialEq` 测试锁定）。
2. **缓存版本不符时丢弃**（不 panic）。
3. **LSP 诊断与 CLI 一致**：多文件项目里，改 A 文件导致 B 文件的跨文件错误（如 E101）也要推送到 B。
4. **LSP 收到未知/畸形输入仍不退出**（既有保证不能退化）。
5. **二进制缓存必须真的更快**（实测报告，不达标就如实说明）。

---

### Task 1: 手写二进制编解码

**Files:**
- Create: `crates/hengc/src/cache_codec.rs`
- Modify: `crates/hengc/src/facts.rs`（给事实类型加 `PartialEq`）
- Modify: `crates/hengc/src/ast.rs`（`Comparison`/`Operand`/`CmpOp` 加 `PartialEq` 已有）

**Interfaces:**
- Produces（`hengc::cache_codec`）：
  - `pub fn encode(facts: &ProgramFacts) -> Vec<u8>`
  - `pub fn decode(bytes: &[u8]) -> Option<ProgramFacts>`
  - 格式：`MAGIC = b"HGC1"` + `u32` 版本（小端） + 编码体。
  - 编码原语（内部）：`put_u32/put_u64/put_i64/put_str/put_vec` 与对应的 `get_*`。
- `facts.rs` 的 `ProgramFacts` / `TypeFact` / `TypeFactKind` / `StateFact` / `SchemaFact` / `FieldFact` / `RuleFact` / `ParamFact` 加 `#[derive(PartialEq)]`（测试用）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/cache_codec.rs`：

```rust
use hengc::cache_codec::{decode, encode};
use hengc::facts::build_hir_facts;

fn facts_of(src: &str) -> hengc::facts::ProgramFacts {
    let ast = hengc::parser::Parser::new(hengc::lexer::Lexer::new(src).tokenize()).parse_program();
    hengc::facts::facts_of(&ast)
}

#[test]
fn encode_decode_roundtrip() {
    let f = facts_of(
        "type Qty = Int(min: 1, max: 9);
         state S { A; B; transitions { A -> B; } }
         schema { Sku { id: Int; qty: Qty; } }
         rule R(q: Qty) {
           context { sku_before = db.Sku.get(q); }
           contract { requires(q >= 1); }
           impl @ai { transition(cur, S.B, expected_version: v); }
         }",
    );
    let bytes = encode(&f);
    let back = decode(&bytes).expect("应能解码");
    assert_eq!(back, f);
}

#[test]
fn decode_rejects_bad_magic() {
    assert!(decode(b"XXXX").is_none());
    assert!(decode(b"").is_none());
}

#[test]
fn decode_rejects_truncated_input() {
    let f = facts_of("type Q = Int;");
    let bytes = encode(&f);
    assert!(decode(&bytes[..bytes.len() - 1]).is_none());
}

#[test]
fn decode_rejects_wrong_version() {
    let mut bytes = encode(&facts_of("type Q = Int;"));
    bytes[4] = 99; // 版本
    assert!(decode(&bytes).is_none());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_codec`
Expected: FAIL（`cannot find module cache_codec`）。

- [ ] **Step 3: 实现 `cache_codec.rs`**

要点：

```rust
//! 手写二进制编解码（无依赖）。
//!
//! 格式：`HGC1`（4 字节）+ 版本 u32 小端 + 编码体。
//! 任何越界/畸形输入都返回 `None`（调用方丢弃缓存）。

const MAGIC: &[u8; 4] = b"HGC1";
const VERSION: u32 = 1;

pub fn encode(f: &ProgramFacts) -> Vec<u8> { ... }
pub fn decode(bytes: &[u8]) -> Option<ProgramFacts> { ... }
```

编码原语：`put_u32`（4 字节 LE）、`put_i64`（8 字节 LE）、`put_str`（u32 长度 + UTF-8 字节）、`put_vec<T>`（u32 长度 + 元素）；解码对应 `get_u32/get_i64/get_str`，全部返回 `Option`，任何越界 → `None`。

枚举编码：`TypeFactKind` 用 u8 标签（0=Int,1=Decimal,2=Id,3=Alias），`Option<i64>` 用 u8 标志 + 值，`Operand` 用 u8 标签（0=Ident,1=Literal,2=Unsupported），`CmpOp` 用 u8（0..5）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_codec`
Expected: PASS（4 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增程序事实的手写二进制编解码"
```

---

### Task 2: cache 改用二进制格式并实测

**Files:**
- Modify: `crates/hengc/src/cache.rs`
- Modify: `crates/hengc/tests/cache_cmd.rs`（缓存文件名与往返测试）
- Create: `crates/hengc/tests/cache_bench.rs`

**Interfaces:**
- `cache::load` / `cache::save` 改用 `cache.hgc`（二进制），编解码走 `cache_codec`。
- 版本不符或解码失败 → 空缓存（不 panic）。
- 诊断仍需序列化（小数据）→ 保留 JSON（或嵌入二进制里，二选一：**简单起见**：诊断单独存 `diagnostics.json`？不——统一存 `.hgc`：诊断也编码）。

**决定**：`.hgc` 文件包含 `version + 每文件的 (path, hash, diagnostics, facts)`。诊断的编码：`code: String, severity: u8, rule: String, line: u32, message: String`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/tests/cache_cmd.rs` 里改现有 `cache_roundtrip` 断言（文件名/接口不变，只换内部格式），并新增：

```rust
#[test]
fn binary_cache_is_smaller_than_json() {
    // 用一份有内容的 facts 对比编码前后大小
    let ast = hengc::parser::Parser::new(
        hengc::lexer::Lexer::new("type Q = Int(min: 1);\nrule R(q: Q) { contract { requires(q >= 1); } impl @ai {} }").tokenize(),
    ).parse_program();
    let f = hengc::facts::facts_of(&ast);
    let bin = hengc::cache_codec::encode(&f);
    let js = serde_json::to_vec(&f).unwrap();
    assert!(bin.len() < js.len(), "二进制应比 JSON 小: bin={} js={}", bin.len(), js.len());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_cmd`
Expected: FAIL（尚未改格式）。

- [ ] **Step 3: 实现二进制缓存**

`cache.rs`：`load` 读 `cache.hgc` → `decode`（魔数/版本不符 → 空缓存）。`save` 写 `cache.hgc`。

- [ ] **Step 4: 运行测试确认通过 + 实测**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_cmd`
Expected: PASS。

随后**实测**（写进最终报告）：对 12k 行的 `/tmp/m4/big.heng` 各跑 3 次「无缓存」与「命中缓存」，报告耗时与缓存体积。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 缓存改用二进制格式"
```

---

### Task 3: LSP 项目索引（跨文件诊断）

**Files:**
- Modify: `crates/hengc/src/lsp/server.rs`
- Create: `crates/hengc/tests/lsp_project.rs`

**Interfaces:**
- `Server` 增加 `project: HashMap<String, String>`（路径 → 文本）—— `initialize` 时扫描 `rootUri` 下的 `.heng` 文件。
- `Server::recheck_project(&self) -> Vec<Diagnostic>` —— 用 `checks::check_files` 跑**整个项目**（文档内容覆盖磁盘内容），得到含跨文件检查的诊断。
- `publish` 改为：先跑项目级检查，再按 URI 过滤出该文档的诊断推送。
- 文档 `didOpen` / `didChange` / `didSave` 后重算并**推送所有已打开文档**的诊断（因为跨文件错误可能出现在别的文档上）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/lsp_project.rs`：

```rust
use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;

fn msg(method: &str, params: serde_json::Value) -> Message {
    Message { id: None, method: method.to_string(), params }
}

fn init(root: &str) -> Vec<u8> {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    s.handle(&Message {
        id: Some(serde_json::json!(1)),
        method: "initialize".into(),
        params: serde_json::json!({"rootUri": format!("file://{}", root)}),
    }, &mut out);
    out
}

#[test]
fn project_index_sees_other_files() {
    let dir = std::env::temp_dir().join("hengc-lsp-proj");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // b.heng 声明了 state S；a.heng 跃迁到不存在的状态 → 跨文件 E101
    std::fs::write(dir.join("b.heng"), "state S { A; B; transitions { A -> B; } }\n").unwrap();
    std::fs::write(dir.join("a.heng"), "rule R() { impl @ai { transition(cur, S.Nope, expected_version: v); } }\n").unwrap();

    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    s.handle(&Message {
        id: Some(serde_json::json!(1)),
        method: "initialize".into(),
        params: serde_json::json!({"rootUri": format!("file://{}", dir.display())}),
    }, &mut out);
    // 打开 a.heng
    s.handle(&msg("textDocument/didOpen", serde_json::json!({
        "textDocument": {"uri": format!("file://{}/a.heng", dir.display()), "text": std::fs::read_to_string(dir.join("a.heng")).unwrap()}
    })), &mut out);
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("E101"), "项目索引应能报出跨文件 E101: {}", text);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test lsp_project`
Expected: FAIL（当前 LSP 只跑单文件 `check_source`，看不到 b.heng 的 state → 不报 E101）。

- [ ] **Step 3: 实现项目索引**

- `initialize`：从 `rootUri` 取目录 → 扫描 `.heng` 文件 → 读入 `project: HashMap<PathBuf, String>`。
- `didOpen/didChange`：更新 `docs`（URI → 文本）。
- `recheck_project`：对每个文件，用 `docs` 里的文本（若打开）否则 `project` 里的 → 调 `checks::check_files`（需要一个把「内存文本」当作文件的入口 → 新增 `checks::check_texts(&[(PathBuf, String)])`）。

**新增 `checks::check_texts`**：

```rust
/// 用内存中的文本做全量检查（含跨文件）。
pub fn check_texts(files: &[(std::path::PathBuf, String)]) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut facts = Vec::new();
    for (_path, text) in files {
        let tokens = Lexer::new(text).tokenize();
        let ast = Parser::new(tokens).parse_program();
        state::check_state(&ast, &mut diags);
        effects::check_effects(&ast, &mut diags);
        transaction::check_transactions(&ast, &mut diags);
        contract::check_contract(&ast, &mut diags);
        idempotency::check_idempotency(&ast, &mut diags);
        facts.push(crate::facts::facts_of(&ast));
    }
    let merged = crate::facts::merge(facts);
    crate::types::check_types(&merged, &mut diags);
    state::check_state_cross(&merged, &mut diags);
    requires_class::check_requires(&merged, &mut diags);
    sort_diagnostics(&mut diags);
    diags
}
```

- `publish(uri)`：`recheck_project()` → 取 `d.rule` 与文档路径匹配？**不行** —— 诊断没有文件路径字段！

**问题**：`Diagnostic` 不带文件路径。多文件项目里要把诊断归属到正确文件，需要路径。

**决定**：`check_texts` 返回 `Vec<(PathBuf, Diagnostic)>`（带路径），LSP 按 URI 过滤。

- **Step 3 补充**：`checks::check_texts` 返回 `Vec<(PathBuf, Diagnostic)>`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: LSP 增加项目索引，诊断包含跨文件检查"
```

---

### Task 4: 变更时推送所有打开文档 + 端到端

**Files:**
- Modify: `crates/hengc/src/lsp/server.rs`
- Create: `crates/hengc/tests/lsp_project_e2e.rs`

- [ ] **Step 1: 写测试**

- 两个文档都打开；改 A 导致 B 的跨文件错误 → B 的诊断也被推送。
- 通过真实子进程验证（同 `lsp_e2e` 的帧读取方式）。

- [ ] **Step 2: 实现**

`didOpen/didChange/didSave` 后：重算项目诊断 → 对**每个已打开的 URI** 推送其诊断（即使为空也要推，以清除旧诊断）。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: LSP 变更时推送所有打开文档的诊断"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M2-3 | PostgreSQL 后端 |
| M3-3 | 按覆盖率缺口自动补测 |

## Self-Review

- **规范覆盖**：M4-2 的实测结论（缓存成本）→ Task 1/2；LSP 与 CLI 诊断一致（遗留 minor）→ Task 3/4。
- **Review Focus 覆盖**：#1 无损往返 → Task 1 的 roundtrip + PartialEq 断言；#2 版本不符丢弃 → Task 1 的 `decode_rejects_wrong_version`；#3 跨文件诊断推送 → Task 3/4 的测试；#4 不退出 → 既有 `lsp_e2e` 保持；#5 实测 → Task 2 的测量。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`cache_codec::encode/decode` 在 Task 1 定义、Task 2 消费；`check_texts` 在 Task 3 定义、Task 4 消费。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
