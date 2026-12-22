# Heng PostgreSQL 后端（M2-3）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 `hengc build --db postgres` 生成**真正落 PostgreSQL** 的项目——持久化、乐观锁、事务全部由 PG 保证。这是 M2 三个后端里的最后一个（内存 → SQLite → PostgreSQL）。

**Architecture:** ① `TableSchema` 的列带类型（`ColumnTy`：`BigInt` / `Text` / `Bool`）——SQLite 忽略它，PG 用它建真列类型；② 新增 `runtime_pg.rs`（`postgres` crate，同步客户端，`RefCell<Client>`），实现与 SQLite 相同的 `Backend` trait；③ `--db postgres` 构建模式。

**Tech Stack:** Rust 1.98（edition 2021）；生成项目加 `postgres = "0.19"`（已离线缓存验证可构建）；测试环境：Docker 里的 `postgres:16-alpine`（`localhost:55432`）。

**Spec:** `Heng 语言总体设计.md`（§3.5 并发/事务/一致性；§2.1 G6 后端可插拔）

---

## Global Constraints

- 不新增 `hengc` 自身依赖（`postgres` 只出现在**生成项目**里）。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 既有 15 个诊断码与全部既有测试行为不得改变（**SQLite 与内存后端必须继续全绿**）。
- 默认构建（无 `--db`）仍**零依赖**。
- 提交信息用 Conventional Commits。

## 列类型映射（本计划的核心契约）

| Heng 类型（value_kind） | `ColumnTy` | SQLite | PostgreSQL |
|---|---|---|---|
| `int`（数值/ID/state/enum） | `BigInt` | INTEGER | BIGINT |
| `text`（String/Bytes） | `Text` | INTEGER | TEXT |
| `bool` | `Bool` | INTEGER | BOOLEAN |

## Review Focus

1. **SQLite 与内存后端不能退化**：全部既有测试（含 `build_sqlite`/`build_persistence`/`build_behavior`）必须仍然通过。
2. **PG 事务是原子的**：事务中写入后失败 → 回滚。
3. **PG 乐观锁由数据库保证**：版本不符 → Conflict，数据不变。
4. **跨进程持久化**：进程 A 写入，进程 B 读到。
5. **`--db postgres` 构建必须离线可用**。

---

### Task 1: `ColumnTy` —— 列类型进入 schema 描述

**Files:**
- Modify: `crates/hengc/src/runtime.rs`（`TableSchema` / 新增 `ColumnTy`、`ColumnSchema`）
- Modify: `crates/hengc/src/codegen.rs`（`generate_schema_desc` 生成带类型的列）
- Modify: `crates/hengc/src/runtime_sqlite.rs`（`columns` 的用法改为 `name`）

**Interfaces:**
- Produces（`runtime`）：
  - `pub enum ColumnTy { BigInt, Text, Bool }`（`#[derive(Debug, Clone, Copy, PartialEq, Eq)]`）
  - `pub struct ColumnSchema { pub name: String, pub ty: ColumnTy }`
  - `TableSchema.columns: Vec<ColumnSchema>`
- `codegen::generate_schema_desc` 用 `value_kind()` 决定列类型：
  - `"text"` → `ColumnTy::Text`；`"bool"` → `ColumnTy::Bool`；其余 → `ColumnTy::BigInt`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/codegen.rs` 的测试模块追加：

```rust
    #[test]
    fn schema_desc_carries_column_types() {
        let code = gen_full(
            "type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; qty: Int; name: String; ok: Bool; } }",
        );
        assert!(code.contains("ColumnTy::BigInt"), "{}", code);
        assert!(code.contains("ColumnTy::Text"), "{}", code);
        assert!(code.contains("ColumnTy::Bool"), "{}", code);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --lib codegen`
Expected: FAIL（`ColumnTy` 不存在）。

- [ ] **Step 3: 实现**

`runtime.rs`：

```rust
/// 列的类型（SQLite 忽略它，PostgreSQL 用它建真列）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnTy {
    BigInt,
    Text,
    Bool,
}

/// 一列。
#[derive(Debug, Clone)]
pub struct ColumnSchema {
    pub name: String,
    pub ty: ColumnTy,
}
```

`TableSchema.columns: Vec<ColumnSchema>`。

`codegen.rs` 的 `generate_schema_desc`：

```rust
let cols: Vec<String> = s
    .fields
    .iter()
    .map(|f| {
        let ty = match value_kind(hir, &f.ty) {
            "text" => "crate::runtime::ColumnTy::Text",
            "bool" => "crate::runtime::ColumnTy::Bool",
            _ => "crate::runtime::ColumnTy::BigInt",
        };
        format!(
            "crate::runtime::ColumnSchema {{ name: \\"{}\\".into(), ty: {} }}",
            f.name, ty
        )
    })
    .collect();
```

`runtime_sqlite.rs` 与 `runtime.rs` 里凡 `ts.columns.join(", ")` / `ts.columns[i]` / `ts.columns[0]` 改为用 `.name`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test`
Expected: PASS（既有测试全绿 + 新测试）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: schema 列带类型（ColumnTy）"
```

---

### Task 2: `runtime_pg.rs` 与 `--db postgres` 构建模式

**Files:**
- Create: `crates/hengc/src/runtime_pg.rs`
- Modify: `crates/hengc/src/codegen.rs`（`RUNTIME_PG_SOURCE`）
- Modify: `crates/hengc/src/main.rs`（`--db postgres`）

**Interfaces:**
- Produces（生成项目里的 `runtime_pg`）：
  - `pub struct PgBackend { client: RefCell<postgres::Client>, schema: Schema, in_tx: Cell<bool> }`
  - `pub fn new(url: &str, schema: Schema) -> Result<Self, DbError>`
  - 实现 `Backend`。
- CLI：`hengc build --db postgres` → Cargo.toml 加 `postgres = "0.19"`；生成 `src/runtime_pg.rs`；`main.rs` 加 `mod runtime_pg;`；`generate_entry` 用 `HENG_PG_URL` 连接。

**PG 端实现要点**：

- DDL：`CREATE TABLE IF NOT EXISTS "T" ("col" BIGINT NOT NULL PRIMARY KEY, "x" TEXT NOT NULL DEFAULT '', "b" BOOLEAN NOT NULL DEFAULT false, ...)`
- `insert`：`INSERT INTO "T" (...) VALUES ($1, ...) ON CONFLICT DO NOTHING`；`execute` 返回 0 行 → `DbError::Conflict`
- `update`：`UPDATE "T" SET ... WHERE "id" = $n [AND "version" = $m]`；0 行 → `DbError::Conflict`
- `get` / `rows`：按 `ColumnTy` 用 `row.get::<_, i64>` / `String` / `bool` 读回 `Value`
- 事务：`batch_execute("BEGIN")` / `COMMIT` / `ROLLBACK`，`in_tx` 标记
- 参数绑定：把 `Value` 转成 `PgVal`（`i64`/`String`/`bool`），取 `&(dyn ToSql + Sync)`

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/build_postgres.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_postgres(dir: &Path) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--db",
            "postgres",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "build 失败:\n{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    dir.join("target/debug/heng_app")
}

#[test]
fn postgres_build_produces_dependency() {
    let dir = std::env::temp_dir().join("hengc-pg-dep");
    build_postgres(&dir);
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("postgres"), "{}", manifest);
    assert!(dir.join("src/runtime_pg.rs").exists());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_postgres`
Expected: FAIL（未知后端 `postgres`）。

- [ ] **Step 3: 实现 `runtime_pg.rs`**

（见上面的要点；结构仿 `runtime_sqlite.rs`，用 `postgres` crate。）

- [ ] **Step 4: 接入 CLI**

`main.rs`：
- `--db` 允许 `postgres`（与 `memory`/`sqlite`）。
- 生成 Cargo.toml 用 `PROJECT_CARGO_TOML_PG`（`postgres = "0.20"`？**用 0.19**，与缓存一致）。
- 写 `src/runtime_pg.rs`；`project_lib_rs` / `project_main_rs` 里加 `mod runtime_pg;`。
- `generate_entry(hir, db_mode)`：`postgres` 模式用
  `std::env::var("HENG_PG_URL").unwrap_or_else(|_| "host=localhost user=postgres".to_string())`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_postgres`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 PostgreSQL 后端与 --db postgres 构建模式"
```

---

### Task 3: PG 端到端 —— 持久化、乐观锁、事务回滚

**Files:**
- Create: `crates/hengc/tests/build_postgres_e2e.rs`

**环境**：Docker 的 `postgres:16-alpine`，`localhost:55432`，用户 `postgres`，密码 `heng`，库 `heng`。测试通过 `HENG_PG_URL` 传入。**测试必须自己建独立 schema/表名以免互相污染** —— 用同一个库但每次测试前 `DROP TABLE IF EXISTS ...`（表名由 schema 决定：`Sku`/`Order`/`StockReservation`）。

- [ ] **Step 1: 写测试**

```rust
// 每个测试：用 psql 或程序连 PG 清表 → 跑生成的 binary → 断言
```

覆盖：
- 持久化：进程 A 写 → 进程 B 读到；
- 乐观锁：错误 version 的 update → Conflict，数据不变；
- 事务回滚：事务内写入后失败 → 数据回到事务前。

- [ ] **Step 2: 运行测试**

Run: `cd /home/bgxs/work/heng && HENG_PG_URL="host=localhost port=55432 user=postgres password=heng dbname=heng" cargo test -p hengc --test build_postgres_e2e`
Expected: PASS。

**若 PG 不可用（环境变量未设 / 连不上）**：测试应**跳过**（`eprintln!` + return），不要失败——让测试在无 PG 的环境里也能通过。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: PostgreSQL 后端端到端（持久化/乐观锁/事务回滚）"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M3-3 | 按覆盖率缺口自动补测 |
| 文档 | README 补 `--db postgres` 用法 |

## Self-Review

- **规范覆盖**：§3.5 事务/乐观锁 → Task 2 的 PG 实现；§2.1 G6 后端可插拔 → 同一 `Backend` trait 的第三个实现。
- **Review Focus 覆盖**：#1 既有后端不退化 → Task 1 后跑全量测试；#2 事务原子 → Task 3；#3 乐观锁 → Task 3；#4 跨进程持久化 → Task 3；#5 离线构建 → Task 2（postgres crate 已缓存）。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`ColumnTy`/`ColumnSchema` 在 Task 1 定义、Task 2 消费；`PgBackend` 在 Task 2 定义、Task 3 使用。
- **比例**：3 个任务对应 3 个可独立验收的交付物。
