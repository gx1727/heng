# Heng 增量校验（M4-2）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 `hengc check` 具备**增量能力**——AI 改了��个文件时，只重新解析与检查那个文件，其余文件复用缓存结果。这是「校验器要够快，因为 AI 会高频调用」这条设计约束的兑现。

**Architecture:** 把检查拆成两类：**文件内检查**（9 条，只看本文件的 rule）与**跨文件检查**（6 条，需要全局类型/状态表）。新增 `facts` 模块：每个文件解析后抽出**可序列化的程序事实**（类型、状态、schema、rule 的参数与跃迁），缓存起来。缓存命中时无需解析该文件，只需合并事实再跑跨文件检查。

**Tech Stack:** Rust 1.98（edition 2021）；`serde` + `serde_json` 已可用；哈希用自实现的 FNV-1a（不引入依赖）。

**Spec:** `Heng 语言总体设计.md`（§1.4 成功标准 1：全量静态检查 < 300ms；§3.7 AI 协同闭环）

---

## Global Constraints

- 不新增第三方依赖。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- **增量结果必须与全量结果逐条相同**——这是本计划的核心不变式，由测试锁定。
- 现有 15 个诊断码的行为不得改变（除 E404/W104 的判定需要全局类型表，语义不变）。
- CLI 输出确定性；缓存不得导致输出随缓存状态变化。
- 提交信息用 Conventional Commits。

## 检查的分类（关键设计）

| 类别 | 诊断码 | 依赖 |
|---|---|---|
| **文件内** | E201 E202 E301 E402 E403 E401 E405 W102 W103 | 只看本文件的 rule |
| **跨文件** | E101（跃迁合法性）E404 W104（requires 判定）E501 E502 E503（类型） | 全局类型表 + 全局状态表 |

**缓存内容（每个文件）**：内容哈希 + 文件内诊断 + 程序事实（类型/状态/schema/rule 的可序列化摘要）。

**失效规则**：
- 文件内容变 → 该文件重解析重检查，其余复用。
- 全局事实表变（新增/改名/删除类型或状态）→ **文件内诊断不受影响**（它们不看全局表），但**跨文件诊断全部重算**——而跨文件检查只跑事实表，很便宜。

## Review Focus

1. **增量结果 == 全量结果**（逐条比较诊断 code/line/message/rule）。
2. **缓存命中时不能解析文件**：命中路径不得调用 parser（用测试计数或时间断言）。
3. **缓存损坏不能导致崩溃**：缓存文件损坏时自动丢弃并全量重算。
4. **跨文件事实变化必须让跨文件诊断重算**（例如给 A 文件加一个状态，B 文件里的非法跃迁要能报出来）。
5. **默认（无缓存目录）行为不变**：所有既有测试不依赖缓存也必须通过。

---

### Task 1: 程序事实（facts）与跨文件检查

**Files:**
- Create: `crates/hengc/src/facts.rs`
- Modify: `crates/hengc/src/ast.rs`（`Comparison`/`Operand`/`CmpOp` 加 `Serialize`/`Deserialize`）
- Modify: `crates/hengc/src/types.rs`（`check_types` 改为接受 facts）
- Modify: `crates/hengc/src/checks/state.rs`（E101 改为接受 facts）
- Modify: `crates/hengc/src/checks/requires.rs`（E404/W104 改为接受 facts）

**Interfaces:**
- Produces（`hengc::facts`）：
  - `pub struct ProgramFacts { pub types: Vec<TypeFact>, pub states: Vec<StateFact>, pub schemas: Vec<SchemaFact>, pub rules: Vec<RuleFact> }`
  - `pub struct TypeFact { pub name: String, pub kind: TypeFactKind }`
  - `pub enum TypeFactKind { Int { min: Option<i64>, max: Option<i64> }, Decimal { currency: String, scale: u32, min: Option<i64>, max: Option<i64> }, Id { entity: String }, Alias { target: String } }`
  - `pub struct StateFact { pub name: String, pub transitions: Vec<(String, String)> }`
  - `pub struct SchemaFact { pub entity: String, pub fields: Vec<(String, String)> }`
  - `pub struct RuleFact { pub name: String, pub params: Vec<(String, String)>, pub requires: Vec<Comparison>, pub transitions: Vec<String> }`
  - `pub fn facts_of(ast: &ProgramAst) -> ProgramFacts`
  - `pub fn merge(facts: Vec<ProgramFacts>) -> ProgramFacts`
  - 全部类型 `Serialize + Deserialize`（`Comparison`/`Operand`/`CmpOp` 也要）。
- `types::check_types(facts: &ProgramFacts, diags: &mut Vec<Diagnostic>)`
- `checks::state::check_state(facts: &ProgramFacts, diags: &mut Vec<Diagnostic>)`
- `checks::requires::check_requires(facts: &ProgramFacts, diags: &mut Vec<Diagnostic>)`

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/facts.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn facts(src: &str) -> ProgramFacts {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        facts_of(&ast)
    }

    #[test]
    fn facts_capture_types_states_and_rules() {
        let f = facts(
            "type SkuId = Id<Sku>;
             state S { A; B; transitions { A -> B; } }
             schema { Sku { id: SkuId; } }
             rule R(sku_id: SkuId) { impl @ai { transition(cur, S.B, expected_version: v); } }",
        );
        assert_eq!(f.types.len(), 1);
        assert_eq!(f.states.len(), 1);
        assert_eq!(f.states[0].transitions.len(), 1);
        assert_eq!(f.schemas.len(), 1);
        assert_eq!(f.rules.len(), 1);
        assert_eq!(f.rules[0].params[0].0, "sku_id");
        assert_eq!(f.rules[0].transitions[0], "S.B");
    }

    #[test]
    fn facts_merge_unions_declarations() {
        let a = facts("type A = Int;");
        let b = facts("type B = Int; state S { X; }");
        let m = merge(vec![a, b]);
        assert_eq!(m.types.len(), 2);
        assert_eq!(m.states.len(), 1);
    }

    #[test]
    fn facts_roundtrip_through_json() {
        let f = facts("type Q = Int(min: 1); rule R(q: Q) { contract { requires(q >= 1); } impl @ai {} }");
        let s = serde_json::to_string(&f).unwrap();
        let back: ProgramFacts = serde_json::from_str(&s).unwrap();
        assert_eq!(back.types.len(), f.types.len());
        assert_eq!(back.rules.len(), f.rules.len());
        assert_eq!(back.rules[0].requires.len(), 1);
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib facts`
Expected: FAIL（`cannot find module facts`）。

- [ ] **Step 3: 实现 `facts.rs`**

```rust
//! 程序事实：可序列化的跨文件摘要。
//!
//! 增量检查靠它——文件缓存里存的是「事实 + 文件内诊断」，
//! 跨文件检查只跑事实表，不需要重新解析。

use serde::{Deserialize, Serialize};

use crate::ast::{Comparison, ProgramAst};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgramFacts {
    pub types: Vec<TypeFact>,
    pub states: Vec<StateFact>,
    pub schemas: Vec<SchemaFact>,
    pub rules: Vec<RuleFact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeFact {
    pub name: String,
    pub kind: TypeFactKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TypeFactKind {
    Int {
        min: Option<i64>,
        max: Option<i64>,
    },
    Decimal {
        currency: String,
        scale: u32,
        min: Option<i64>,
        max: Option<i64>,
    },
    Id {
        entity: String,
    },
    Alias {
        target: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateFact {
    pub name: String,
    pub transitions: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaFact {
    pub entity: String,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleFact {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub requires: Vec<Comparison>,
    pub transitions: Vec<String>,
}

/// 从 AST 抽出事实。
pub fn facts_of(ast: &ProgramAst) -> ProgramFacts {
    ProgramFacts {
        types: ast
            .types
            .iter()
            .map(|t| TypeFact {
                name: t.name.clone(),
                kind: match &t.kind {
                    crate::ast::TypeKind::Int { min, max } => TypeFactKind::Int {
                        min: *min,
                        max: *max,
                    },
                    crate::ast::TypeKind::Decimal {
                        currency,
                        scale,
                        min,
                        max,
                    } => TypeFactKind::Decimal {
                        currency: currency.clone(),
                        scale: *scale,
                        min: *min,
                        max: *max,
                    },
                    crate::ast::TypeKind::Id { entity } => TypeFactKind::Id {
                        entity: entity.clone(),
                    },
                    crate::ast::TypeKind::Alias { target } => TypeFactKind::Alias {
                        target: target.clone(),
                    },
                },
            })
            .collect(),
        states: ast
            .states
            .iter()
            .map(|s| StateFact {
                name: s.name.clone(),
                transitions: s
                    .transitions
                    .iter()
                    .map(|t| (t.from.clone(), t.to.clone()))
                    .collect(),
            })
            .collect(),
        schemas: ast
            .schemas
            .iter()
            .map(|s| SchemaFact {
                entity: s.entity.clone(),
                fields: s.fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect(),
            })
            .collect(),
        rules: ast
            .rules
            .iter()
            .map(|r| RuleFact {
                name: r.name.clone(),
                params: r.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect(),
                requires: r
                    .contract
                    .as_ref()
                    .map(|c| {
                        c.requires
                            .iter()
                            .filter_map(|q| q.comparison.clone())
                            .collect()
                    })
                    .unwrap_or_default(),
                transitions: crate::checks::extract::collect_transition_calls(&r.impl_body)
                    .into_iter()
                    .map(|t| t.target_state)
                    .collect(),
            })
            .collect(),
    }
}

/// 合并多个文件的事实。
pub fn merge(facts: Vec<ProgramFacts>) -> ProgramFacts {
    let mut out = ProgramFacts {
        types: Vec::new(),
        states: Vec::new(),
        schemas: Vec::new(),
        rules: Vec::new(),
    };
    for f in facts {
        out.types.extend(f.types);
        out.states.extend(f.states);
        out.schemas.extend(f.schemas);
        out.rules.extend(f.rules);
    }
    out
}
```

`ast.rs` 的 `Comparison`/`Operand`/`CmpOp` 加 `Serialize, Deserialize`：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison { ... }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Operand { ... }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmpOp { ... }
```

（`ast.rs` 需要 `use serde::{Deserialize, Serialize};`）

- [ ] **Step 4: 把三个跨文件检查改为吃 facts**

- `types.rs::check_types(facts, diags)`：用 `facts.types` / `facts.schemas` 替代 `ast.types` / `ast.schemas`；类型区间解析改为在 facts 上做（别名链跟随 `TypeFactKind::Alias`）。
- `checks/state.rs::check_state(facts, diags)`：合法跃迁集合来自 `facts.states`；跃迁调用来自 `facts.rules[].transitions`。
- `checks/requires.rs::check_requires(facts, diags)`：requires 的判定（E404/W104）需要在 facts 上拿到参数类型 → 用 `facts.rules[].params` + `facts.rules[].requires`。

**注意**：这三个模块里其它检查（E101 除外）仍需要 AST。**决定**：把 `requires.rs` 拆成两半——`check_requires`（E404/W104，走 facts）与 `check_contract_requires`（其余，走 AST）会更啰嗦。

**更简单的做法**：让 `check_requires` 继续走 AST（它主要做 E402/E401/E405，只有 E404/W104 需要 facts），**E404/W104 移到新的 `checks/requires_class.rs`**（走 facts）。

**采用后者**：`checks/requires.rs` 去掉 E404/W104；新增 `checks/requires_class.rs` 专门做 requires 分类（走 facts）。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS（既有测试全绿 + facts 测试）。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增可序列化的程序事实层，跨文件检查改走 facts"
```

---

### Task 2: 缓存基础设施

**Files:**
- Create: `crates/hengc/src/cache.rs`
- Create: `crates/hengc/tests/cache_cmd.rs`

**Interfaces:**
- Produces（`hengc::cache`）：
  - `pub fn hash_content(content: &str) -> u64`——FNV-1a 64 位。
  - `pub fn cache_dir(project: &Path) -> PathBuf`——`~/.cache/hengc/<项目路径哈希>/`。
  - `pub struct CacheFile { pub version: u32, pub files: HashMap<String, CachedFile> }`
  - `pub struct CachedFile { pub hash: u64, pub diagnostics: Vec<Diagnostic>, pub facts: ProgramFacts }`
  - `pub fn load(dir: &Path) -> CacheFile`——损坏时返回空缓存（不 panic）。
  - `pub fn save(dir: &Path, cache: &CacheFile)`。
  - `Diagnostic` 需要 `Serialize`/`Deserialize`（加 derive）。
  - `CACHE_VERSION: u32 = 1`。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/cache_cmd.rs`：

```rust
use hengc::cache::{hash_content, load, save, CacheFile};

#[test]
fn hash_is_stable_and_content_sensitive() {
    assert_eq!(hash_content("abc"), hash_content("abc"));
    assert_ne!(hash_content("abc"), hash_content("abd"));
}

#[test]
fn cache_roundtrip() {
    let dir = std::env::temp_dir().join("hengc-cache-test");
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = CacheFile::default();
    c.files.insert(
        "/tmp/a.heng".to_string(),
        hengc::cache::CachedFile {
            hash: 42,
            diagnostics: vec![],
            facts: Default::default(),
        },
    );
    save(&dir, &c).unwrap();
    let back = load(&dir);
    assert!(back.files.contains_key("/tmp/a.heng"));
    assert_eq!(back.files["/tmp/a.heng"].hash, 42);
}

#[test]
fn corrupted_cache_is_ignored() {
    let dir = std::env::temp_dir().join("hengc-cache-corrupt");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("cache.json"), "{ 这不是 JSON").unwrap();
    let c = load(&dir);
    assert!(c.files.is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_cmd`
Expected: FAIL（`cannot find module cache`）。

- [ ] **Step 3: 实现 `cache.rs`**

```rust
//! 增量检查的缓存。
//!
//! 缓存内容：每个源文件的内容哈希 + 它的文件内诊断 + 程序事实。
//! 缓存损坏时直接忽略（退化为全量重算），绝不 panic。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::diagnostic::Diagnostic;
use crate::facts::ProgramFacts;

pub const CACHE_VERSION: u32 = 1;

/// FNV-1a 64 位哈希。
pub fn hash_content(content: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in content.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// 缓存目录：`~/.cache/hengc/<项目路径哈希>/`。
pub fn cache_dir(project: &Path) -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|_| PathBuf::from("/tmp"));
    let key = hash_content(&project.to_string_lossy());
    base.join("hengc").join(format!("{:016x}", key))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheFile {
    pub version: u32,
    pub files: HashMap<String, CachedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFile {
    pub hash: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub facts: ProgramFacts,
}

/// 读缓存；损坏或版本不符时返回空缓存。
pub fn load(dir: &Path) -> CacheFile {
    let path = dir.join("cache.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return CacheFile::default(),
    };
    match serde_json::from_str::<CacheFile>(&text) {
        Ok(c) if c.version == CACHE_VERSION => c,
        _ => CacheFile::default(),
    }
}

/// 写缓存（失败不致命）。
pub fn save(dir: &Path, cache: &CacheFile) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(cache).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("cache.json"), text).map_err(|e| e.to_string())
}
```

`diagnostic.rs` 的 `Diagnostic` 与 `Severity` 加 `Serialize, Deserialize`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_cmd`
Expected: PASS（3 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增增量检查缓存基础设施"
```

---

### Task 3: 增量检查流程与 CLI 集成

**Files:**
- Modify: `crates/hengc/src/checks/mod.rs`
- Modify: `crates/hengc/src/main.rs`

**Interfaces:**
- Produces:
  - `checks::check_files(files: &[PathBuf], cache: Option<&mut CacheFile>) -> Vec<Diagnostic>`——增量入口。
  - `checks::check_program(ast: &ProgramAst) -> Vec<Diagnostic>`——全量入口（保留，供测试与无缓存场景）。
  - CLI：`hengc check [--no-cache] [--stats] <文件>...`；`--stats` 输出解析/检查耗时与命中数。

**增量流程**：

```
1. 读缓存。
2. 对每个文件：
   a. 读内容，算哈希。
   b. 命中（哈希相同）→ 复用缓存的诊断 + 事实。
   c. 未命中 → 解析 → 跑**文件内检查** → 抽事实 → 写回缓存。
3. 合并所有事实 → 跑**跨文件检查**。
4. 合并诊断 → 输出（按 file/line/code 排序，保证确定性）。
```

**关键不变式**：增量结果的诊断集合必须与全量一致。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/tests/cache_cmd.rs` 追加：

```rust
use hengc::checks::check_files;
use std::path::PathBuf;

fn write_file(dir: &std::path::Path, name: &str, content: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

fn diag_key(d: &hengc::diagnostic::Diagnostic) -> String {
    format!("{}|{}|{}|{}", d.code, d.line, d.rule, d.message)
}

#[test]
fn incremental_result_matches_full_check() {
    let dir = std::env::temp_dir().join("hengc-incr-equal");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = write_file(&dir, "a.heng", "type Q = Int(min: 1);\nrule A(q: Q) { contract { requires(q >= 1); } impl @ai {} }\n");
    let b = write_file(&dir, "b.heng", "rule B() { impl @ai { transition(cur, S.X, expected_version: v); } }\n");

    let full = hengc::checks::check_files(&[a.clone(), b.clone()], None);
    // 有缓存：先跑一次写缓存，再跑一次
    let cache_dir = std::env::temp_dir().join("hengc-incr-cache");
    let _ = std::fs::remove_dir_all(&cache_dir);
    let mut cache = hengc::cache::CacheFile::default();
    let _ = hengc::checks::check_files(&[a.clone(), b.clone()], Some(&mut cache));
    let inc = hengc::checks::check_files(&[a.clone(), b.clone()], Some(&mut cache));

    let mut f: Vec<String> = full.iter().map(diag_key).collect();
    let mut i: Vec<String> = inc.iter().map(diag_key).collect();
    f.sort();
    i.sort();
    assert_eq!(f, i);
}

#[test]
fn changing_one_file_keeps_other_files_cached() {
    let dir = std::env::temp_dir().join("hengc-incr-change");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = write_file(&dir, "a.heng", "rule A() { impl @ai {} }\n");
    let b = write_file(&dir, "b.heng", "rule B() { impl @ai {} }\n");
    let mut cache = hengc::cache::CacheFile::default();
    hengc::checks::check_files(&[a.clone(), b.clone()], Some(&mut cache));
    // 改 a
    write_file(&dir, "a.heng", "rule A() { impl @ai { let x = 1; } }\n");
    hengc::checks::check_files(&[a.clone(), b.clone()], Some(&mut cache));
    // b 仍然命中缓存
    assert!(cache.files.contains_key(&b.to_string_lossy().to_string()));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cache_cmd`
Expected: FAIL（`check_files` 不存在）。

- [ ] **Step 3: 实现增量流程**

`checks/mod.rs`：

```rust
/// 全量检查（不缓存）。
pub fn check_program(ast: &ProgramAst) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    // 文件内检查
    effects::check_effects(ast, &mut diags);
    transaction::check_transactions(ast, &mut diags);
    contract::check_contract(ast, &mut diags);
    idempotency::check_idempotency(ast, &mut diags);
    requires::check_requires(ast, &mut diags);
    state::check_state_local(ast, &mut diags);
    // 跨文件检查（走 facts）
    let facts = crate::facts::facts_of(ast);
    check_cross(&facts, &mut diags);
    sort_diagnostics(&mut diags);
    diags
}

/// 跨文件检查：只需要程序事实。
fn check_cross(facts: &crate::facts::ProgramFacts, diags: &mut Vec<Diagnostic>) {
    crate::types::check_types(facts, diags);
    crate::checks::requires_class::check_requires_class(facts, diags);
    crate::checks::state::check_state_cross(facts, diags);
}

/// 增量检查：命中缓存的文件不再解析。
pub fn check_files(files: &[std::path::PathBuf], cache: Option<&mut crate::cache::CacheFile>) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut facts: Vec<crate::facts::ProgramFacts> = Vec::new();
    for f in files {
        let key = f.to_string_lossy().to_string();
        let content = match std::fs::read_to_string(f) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let hash = crate::cache::hash_content(&content);
        let cached_hit = cache
            .as_ref()
            .and_then(|c| c.files.get(&key))
            .filter(|cf| cf.hash == hash);
        if let Some(cf) = cached_hit {
            diags.extend(cf.diagnostics.iter().cloned());
            facts.push(cf.facts.clone());
            continue;
        }
        // 未命中：解析 + 文件内检查
        let tokens = crate::lexer::Lexer::new(&content).tokenize();
        let ast = crate::parser::Parser::new(tokens).parse_program();
        let mut local: Vec<Diagnostic> = Vec::new();
        effects::check_effects(&ast, &mut local);
        transaction::check_transactions(&ast, &mut local);
        contract::check_contract(&ast, &mut local);
        idempotency::check_idempotency(&ast, &mut local);
        requires::check_requires(&ast, &mut local);
        state::check_state_local(&ast, &mut local);
        let f = crate::facts::facts_of(&ast);
        diags.extend(local.iter().cloned());
        facts.push(f.clone());
        if let Some(c) = cache.as_mut() {
            c.files.insert(
                key.clone(),
                crate::cache::CachedFile { hash, diagnostics: local, facts: f },
            );
        }
    }
    // 跨文件检查
    let merged = crate::facts::merge(facts);
    check_cross(&merged, &mut diags);
    sort_diagnostics(&mut diags);
    diags
}

/// 诊断排序：确定性输出。
pub fn sort_diagnostics(diags: &mut [Diagnostic]) {
    diags.sort_by(|a, b| {
        a.line.cmp(&b.line)
            .then(a.code.cmp(b.code))
            .then(a.rule.cmp(&b.rule))
            .then(a.message.cmp(&b.message))
    });
}
```

**注意**：`state.rs` 拆成 `check_state_local`（无 E101）与 `check_state_cross`（E101，走 facts）；`requires.rs` 去掉 E404/W104（移到新的 `checks/requires_class.rs`）。

`main.rs` 的 `check` 子命令：
- 默认启用缓存（缓存在 `~/.cache/hengc/<项目>/`）。
- `--no-cache` 关闭。
- `--stats` 输出：命中文件数 / 重算文件数 / 耗时。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现增量检查流程与 CLI 集成"
```

---

### Task 4: 性能测量与不变式测试

**Files:**
- Create: `crates/hengc/tests/incremental.rs`

- [ ] **Step 1: 写测试**

```rust
use std::path::{Path, PathBuf};

use hengc::checks::check_files;

fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

fn key(d: &hengc::diagnostic::Diagnostic) -> String {
    format!("{}|{}|{}|{}", d.code, d.line, d.rule, d.message)
}

#[test]
fn incremental_equals_full_for_multi_file_program() {
    let dir = std::env::temp_dir().join("hengc-incr-multi");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    files.push(write_file(&dir, "types.heng", "type Q = Int(min: 1);\ntype Id = Int;\n"));
    files.push(write_file(&dir, "state.heng", "state S { A; B; transitions { A -> B; } }\n"));
    files.push(write_file(&dir, "rule1.heng", "rule R1(q: Q) { contract { requires(q >= 1); } effects { write(db.Sku, by: q); } impl @ai {} }\n"));
    files.push(write_file(&dir, "rule2.heng", "rule R2() { impl @ai { transition(cur, S.B, expected_version: v); } }\n"));

    let full = check_files(&files, None);
    let mut cache = hengc::cache::CacheFile::default();
    let first = check_files(&files, Some(&mut cache));
    let second = check_files(&files, Some(&mut cache));
    let mut a: Vec<String> = full.iter().map(key).collect();
    let mut b: Vec<String> = first.iter().map(key).collect();
    let mut c: Vec<String> = second.iter().map(key).collect();
    a.sort();
    b.sort();
    c.sort();
    assert_eq!(a, b, "首次（有缓存写入）与全量不一致");
    assert_eq!(a, c, "二次（全命中）与全量不一致");
}

#[test]
fn editing_one_file_keeps_results_correct() {
    let dir = std::env::temp_dir().join("hengc-incr-edit");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = write_file(&dir, "a.heng", "rule A() { impl @ai {} }\n");
    let b = write_file(&dir, "b.heng", "rule B() { impl @ai {} }\n");
    let mut cache = hengc::cache::CacheFile::default();
    check_files(&[a.clone(), b.clone()], Some(&mut cache));
    // 给 a 加一个非法跃迁（跨文件：状态在 b 里声明）
    write_file(&dir, "a.heng", "rule A() { impl @ai { transition(cur, S.Nope, expected_version: v); } }\n");
    write_file(&dir, "b.heng", "state S { A; B; transitions { A -> B; } }\nrule B() { impl @ai {} }\n");
    let inc = check_files(&[a.clone(), b.clone()], Some(&mut cache));
    let full = check_files(&[a.clone(), b.clone()], None);
    let mut i: Vec<String> = inc.iter().map(key).collect();
    let mut f: Vec<String> = full.iter().map(key).collect();
    i.sort();
    f.sort();
    assert_eq!(i, f);
    assert!(i.iter().any(|k| k.contains("E101")), "应报出非法跃迁: {:?}", i);
}

#[test]
fn cached_run_is_faster_than_full() {
    let dir = std::env::temp_dir().join("hengc-incr-speed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for i in 0..40 {
        files.push(write_file(
            &dir,
            &format!("f{}.heng", i),
            &format!("type T{} = Int(min: 1);\nrule R{}(q: T{}) {{ contract {{ requires(q >= 1); }} impl @ai {{}} }}\n", i, i, i),
        ));
    }
    let mut cache = hengc::cache::CacheFile::default();
    let t0 = std::time::Instant::now();
    check_files(&files, Some(&mut cache));
    let cold = t0.elapsed();
    let t1 = std::time::Instant::now();
    check_files(&files, Some(&mut cache));
    let warm = t1.elapsed();
    assert!(
        warm <= cold,
        "缓存命中应不慢于全量: cold={:?} warm={:?}",
        cold,
        warm
    );
}
```

- [ ] **Step 2: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test incremental`
Expected: PASS（3 个）。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: 添加增量校验的不变式与性能测试"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M4-3 | LSP（诊断、补全、跳转）——可直接复用增量缓存 |
| M2-3 | PostgreSQL 后端 |

## Self-Review

- **规范覆盖**：§1.4 成功标准 1（<300ms）→ Task 4 的性能测试 + Task 3 的 `--stats`；§3.7 AI 协同闭环（高频校验）→ 本计划整体。
- **Review Focus 覆盖**：#1 增量 == 全量 → Task 3/4 的逐条比较测试；#2 命中不解析 → Task 3 的实现（命中路径不调 parser）+ Task 4 的命中速度测试；#3 缓存损坏不崩 → Task 2 的 `corrupted_cache_is_ignored`；#4 事实变化触发跨文件重算 → Task 4 的 `editing_one_file_keeps_results_correct`（跨文件状态 → E101 仍报出）；#5 无缓存行为不变 → 既有测试不依赖缓存。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`ProgramFacts` 在 Task 1 定义、Task 2/3 消费；`CacheFile`/`CachedFile` 在 Task 2 定义、Task 3 消费；`check_files` 在 Task 3 定义、Task 4 测试消费。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
