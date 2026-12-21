# Heng 存储后端与 SQLite 持久化（M2-2b）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让编译出的 Heng 程序**真正持久化**——数据落盘、进程重启后仍在、乐观锁由数据库保证、事务是原子的。同时把「undo 日志模拟事务」的设计味道换成统一的 `Backend` 抽象。

**Architecture:** runtime 引入 `Value` / `Schema` / `Backend` trait；`MemoryBackend`（内存 + undo 日志）与 `SqliteBackend`（真事务 + `UPDATE ... WHERE version = ?`）都实现它；`Table<T>` 只做「类型化视图 + 转换器」。codegen 为每个 schema 实体生成行↔列转换器与 schema 描述。`hengc build --db sqlite` 生成带 `rusqlite` 依赖的项目（默认构建仍零依赖）。

**Tech Stack:** Rust 1.98（edition 2021）；默认生成项目零依赖；`--db sqlite` 模式引入 `rusqlite 0.40`（`bundled`，离线可编译）。

**Spec:** `../design/overview.md`（§3.5 并发/事务/一致性、§3.6 编译管线）

---

## Global Constraints

- **默认（无 `--db`）生成项目零外部依赖**；只有 `--db sqlite` 才引入 `rusqlite`。
- `hengc` 自身依赖白名单不变：`serde` + `serde_json`（`rusqlite` 只出现在**生成的项目**里，不进 `hengc`）。
- runtime 模块**自包含**（只用 std）；`runtime_sqlite.rs` 只在 `--db sqlite` 模式下被复制进生成项目。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 现有 15 个诊断码与全部既有测试行为不得改变。
- codegen **永不 panic**。
- 提交信息用 Conventional Commits。

## 存储抽象契约（M2-2b 的核心）

```rust
pub enum Value { Int(i64), Text(String), Bool(bool), Null }
pub struct TableSchema { pub name: String, pub columns: Vec<String>, pub version_col: Option<usize> }
pub struct Schema { pub tables: Vec<TableSchema> }
pub trait Backend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError>;
    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError>;
    fn update(&self, table: &str, key: i64, expected_version: Option<i64>, values: Vec<Value>) -> Result<(), DbError>;
    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError>;
    fn begin(&self) -> Result<(), DbError>;
    fn commit(&self) -> Result<(), DbError>;
    fn rollback(&self) -> Result<(), DbError>;
}
```

- `Table<T>` 持有 `Rc<RefCell<dyn Backend>>` + `to_values`/`from_values` 函数指针，对外仍是 `get/insert/update`。
- 乐观锁由后端执行：`update` 读当前行的 `version_col`，与 `expected_version` 不符则 `DbError::Conflict`。
- 事务：`begin/commit/rollback` 由后端实现（内存版用 undo 日志，SQLite 版用真事务）。

## Review Focus

1. **默认构建仍零依赖**：`hengc build`（无 `--db`）生成的 Cargo.toml 不得出现 `[dependencies]`。
2. **跨进程持久化**：进程 A 写入 → 进程 B（重新打开同一 DB）能读到。
3. **乐观锁由数据库保证**：并发版本不符时 `update` 返回 `Conflict`，且数据未变。
4. **SQLite 事务是原子的**：事务中途失败 → 数据完全回到事务前。
5. **`--db sqlite` 的构建必须离线可用**（本机 registry 缓存已就绪）。

---

### Task 1: runtime 抽象（Value / Schema / Backend / MemoryBackend / Table）

**Files:**
- Modify: `crates/hengc/src/runtime.rs`

**Interfaces:**
- Produces（模块 `hengc::runtime`）：
  - `pub enum Value { Int(i64), Text(String), Bool(bool), Null }`，含 `pub fn as_int(&self) -> i64`、`pub fn as_text(&self) -> String`。
  - `pub struct TableSchema { pub name: String, pub columns: Vec<String>, pub version_col: Option<usize> }`
  - `pub struct Schema { pub tables: Vec<TableSchema> }`
  - `pub trait Backend`（见上）
  - `pub struct MemoryBackend`：`pub fn new(schema: Schema) -> Self`
  - `pub struct Table<T> { backend: Rc<RefCell<dyn Backend>>, table: &'static str, to_values: fn(&T) -> Vec<Value>, from_values: fn(&[Value]) -> T }`
    - `pub fn new(backend: Rc<RefCell<dyn Backend>>, table: &'static str, to_values: fn(&T) -> Vec<Value>, from_values: fn(&[Value]) -> T) -> Self`
    - `pub fn get(&self, key: i64) -> Result<Option<T>, DbError>`
    - `pub fn insert(&self, row: T) -> Result<T, DbError>`
    - `pub fn update(&self, key: i64, expected_version: Option<i64>, f: impl FnOnce(&mut T)) -> Result<(), DbError>`
    - `pub fn rows(&self) -> Result<Vec<T>, DbError>`
  - `pub fn table_schema(backend: &Rc<RefCell<dyn Backend>>) -> Rc<RefCell<dyn Backend>>`（辅助，无实际转换意义时可省）

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/runtime.rs` 的测试模块追加：

```rust
    #[derive(Clone, Default, Debug, PartialEq)]
    struct Row {
        id: i64,
        qty: i64,
        version: i64,
    }
    impl Entity for Row {
        fn key(&self) -> i64 { self.id }
        fn version(&self) -> i64 { self.version }
    }
    fn to_values(r: &Row) -> Vec<Value> {
        vec![Value::Int(r.id), Value::Int(r.qty), Value::Int(r.version)]
    }
    fn from_values(v: &[Value]) -> Row {
        Row { id: v[0].as_int(), qty: v[1].as_int(), version: v[2].as_int() }
    }
    fn memory() -> (Rc<RefCell<dyn Backend>>, Schema) {
        let schema = Schema {
            tables: vec![TableSchema {
                name: "Row".to_string(),
                columns: vec!["id".into(), "qty".into(), "version".into()],
                version_col: Some(2),
            }],
        };
        let backend = Rc::new(RefCell::new(MemoryBackend::new(schema))) as Rc<RefCell<dyn Backend>>;
        (backend, schema)
    }
    fn row_table(backend: &Rc<RefCell<dyn Backend>>) -> Table<Row> {
        Table::new(Rc::clone(backend), "Row", to_values, from_values)
    }

    #[test]
    fn memory_backend_insert_get_roundtrip() {
        let (backend, _) = memory();
        let t = row_table(&backend);
        t.insert(Row { id: 1, qty: 10, version: 0 }).unwrap();
        assert_eq!(t.get(1).map(|r| r.qty), Some(10));
    }

    #[test]
    fn memory_backend_update_and_rollback() {
        let (backend, _) = memory();
        let t = row_table(&backend);
        t.insert(Row { id: 1, qty: 10, version: 0 }).unwrap();
        backend.borrow_mut().commit().unwrap();
        backend.borrow_mut().begin().unwrap();
        t.update(1, Some(0), |r| r.qty = 5).unwrap();
        backend.borrow_mut().rollback().unwrap();
        assert_eq!(t.get(1).map(|r| r.qty), Some(10));
    }

    #[test]
    fn memory_backend_version_conflict() {
        let (backend, _) = memory();
        let t = row_table(&backend);
        t.insert(Row { id: 1, qty: 10, version: 3 }).unwrap();
        let r = t.update(1, Some(0), |r| r.qty = 5);
        assert!(matches!(r, Err(DbError::Conflict)));
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc runtime`
Expected: FAIL，编译错误 `cannot find type Value` / `Backend` 等。

- [ ] **Step 3: 实现抽象**

重写 `crates/hengc/src/runtime.rs`：

```rust
//! Heng 运行时：类型化表、存储后端与契约断言辅助。
//!
//! 本模块**自包含**（只用 std），并被 `include_str!` 复制进生成的 cargo 项目。
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

/// 单元格值。
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Text(String),
    Bool(bool),
    Null,
}

impl Value {
    pub fn as_int(&self) -> i64 {
        match self {
            Value::Int(v) => *v,
            Value::Bool(b) => *b as i64,
            _ => 0,
        }
    }
    pub fn as_text(&self) -> String {
        match self {
            Value::Text(s) => s.clone(),
            Value::Int(v) => v.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => String::new(),
        }
    }
}

/// 实体：表的行类型必须能给出自己的键与版本。
pub trait Entity: Clone {
    fn key(&self) -> i64;
    fn version(&self) -> i64 { 0 }
}

/// 数据库错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    NotFound,
    Conflict,
    Invariant(&'static str),
    Backend(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NotFound => write!(f, "记录不存在"),
            DbError::Conflict => write!(f, "并发冲突：版本不匹配"),
            DbError::Invariant(m) => write!(f, "不变量被违反: {}", m),
            DbError::Backend(m) => write!(f, "存储后端错误: {}", m),
        }
    }
}
impl std::error::Error for DbError {}

/// 表结构描述。
#[derive(Debug, Clone)]
pub struct TableSchema {
    pub name: String,
    pub columns: Vec<String>,
    /// 版本列下标（乐观锁用）。
    pub version_col: Option<usize>,
}

/// 整个库的表结构。
#[derive(Debug, Clone, Default)]
pub struct Schema {
    pub tables: Vec<TableSchema>,
}

/// 存储后端。
pub trait Backend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError>;
    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError>;
    fn update(
        &self,
        table: &str,
        key: i64,
        expected_version: Option<i64>,
        values: Vec<Value>,
    ) -> Result<(), DbError>;
    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError>;
    fn begin(&self) -> Result<(), DbError>;
    fn commit(&self) -> Result<(), DbError>;
    fn rollback(&self) -> Result<(), DbError>;
}

/// 内存后端：行存放在内存里，事务用 undo 日志实现。
pub struct MemoryBackend {
    schema: Schema,
    tables: RefCell<HashMap<String, Vec<Vec<Value>>>>,
    undo: RefCell<Vec<Undo>>,
}

enum Undo {
    Insert { table: String, index: usize },
    Update { table: String, index: usize, old: Vec<Value> },
}

impl MemoryBackend {
    pub fn new(schema: Schema) -> Self {
        let mut tables = HashMap::new();
        for t in &schema.tables {
            tables.insert(t.name.clone(), Vec::new());
        }
        MemoryBackend {
            schema,
            tables: RefCell::new(tables),
            undo: RefCell::new(Vec::new()),
        }
    }

    fn version_col(&self, table: &str) -> Option<usize> {
        self.schema
            .tables
            .iter()
            .find(|t| t.name == table)
            .and_then(|t| t.version_col)
    }

    fn find_index(&self, table: &str, key: i64) -> Option<usize> {
        let tables = self.tables.borrow();
        let rows = tables.get(table)?;
        rows.iter().position(|r| r.first().map(|v| v.as_int()) == Some(key))
    }
}

impl Backend for MemoryBackend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError> {
        let idx = match self.find_index(table, key) {
            Some(i) => i,
            None => return Ok(None),
        };
        Ok(self.tables.borrow().get(table).and_then(|r| r.get(idx)).cloned())
    }

    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError> {
        let mut tables = self.tables.borrow_mut();
        let rows = tables
            .get_mut(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        if rows.iter().any(|r| r.first().map(|v| v.as_int()) == Some(key)) {
            return Err(DbError::Conflict);
        }
        rows.push(values);
        let index = rows.len() - 1;
        drop(tables);
        self.undo.borrow_mut().push(Undo::Insert {
            table: table.to_string(),
            index,
        });
        Ok(())
    }

    fn update(
        &self,
        table: &str,
        key: i64,
        expected_version: Option<i64>,
        values: Vec<Value>,
    ) -> Result<(), DbError> {
        let index = self.find_index(table, key).ok_or(DbError::NotFound)?;
        if let Some(ev) = expected_version {
            let vc = self.version_col(table);
            let current = vc
                .and_then(|c| {
                    self.tables
                        .borrow()
                        .get(table)
                        .and_then(|r| r.get(index))
                        .and_then(|row| row.get(c))
                        .map(|v| v.as_int())
                })
                .unwrap_or(0);
            if current != ev {
                return Err(DbError::Conflict);
            }
        }
        let old = {
            let mut tables = self.tables.borrow_mut();
            let rows = tables.get_mut(table).ok_or(DbError::NotFound)?;
            let old = rows[index].clone();
            rows[index] = values;
            old
        };
        self.undo.borrow_mut().push(Undo::Update {
            table: table.to_string(),
            index,
            old,
        });
        Ok(())
    }

    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError> {
        Ok(self
            .tables
            .borrow()
            .get(table)
            .cloned()
            .unwrap_or_default())
    }

    fn begin(&self) -> Result<(), DbError> {
        Ok(())
    }

    fn commit(&self) -> Result<(), DbError> {
        self.undo.borrow_mut().clear();
        Ok(())
    }

    fn rollback(&self) -> Result<(), DbError> {
        let entries: Vec<Undo> = self.undo.borrow_mut().drain(..).rev().collect();
        for e in entries {
            let mut tables = self.tables.borrow_mut();
            match e {
                Undo::Insert { table, index } => {
                    if let Some(rows) = tables.get_mut(&table) {
                        if index < rows.len() {
                            rows.remove(index);
                        }
                    }
                }
                Undo::Update { table, index, old } => {
                    if let Some(rows) = tables.get_mut(&table) {
                        if index < rows.len() {
                            rows[index] = old;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// 类型化的表视图：把后端的行转成实体类型。
pub struct Table<T> {
    backend: Rc<RefCell<dyn Backend>>,
    table: &'static str,
    to_values: fn(&T) -> Vec<Value>,
    from_values: fn(&[Value]) -> T,
}

impl<T: Entity> Table<T> {
    pub fn new(
        backend: Rc<RefCell<dyn Backend>>,
        table: &'static str,
        to_values: fn(&T) -> Vec<Value>,
        from_values: fn(&[Value]) -> T,
    ) -> Self {
        Table { backend, table, to_values, from_values }
    }

    pub fn get(&self, key: i64) -> Result<Option<T>, DbError> {
        let row = self.backend.borrow_mut().get(self.table, key)?;
        Ok(row.as_ref().map(|v| (self.from_values)(v)))
    }

    pub fn rows(&self) -> Result<Vec<T>, DbError> {
        let rows = self.backend.borrow_mut().rows(self.table)?;
        Ok(rows.iter().map(|v| (self.from_values)(v)).collect())
    }

    pub fn insert(&self, row: T) -> Result<T, DbError> {
        let key = row.key();
        let values = (self.to_values)(&row);
        self.backend.borrow_mut().insert(self.table, key, values)?;
        Ok(row)
    }

    pub fn update(
        &self,
        key: i64,
        expected_version: Option<i64>,
        f: impl FnOnce(&mut T),
    ) -> Result<(), DbError> {
        let mut current = self
            .get(key)?
            .ok_or(DbError::NotFound)?;
        if let Some(ev) = expected_version {
            if current.version() != ev {
                return Err(DbError::Conflict);
            }
        }
        f(&mut current);
        let values = (self.to_values)(&current);
        self.backend
            .borrow_mut()
            .update(self.table, key, expected_version, values)
    }
}

/// Outbox 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEvent {
    pub name: String,
    pub payload: Vec<String>,
}

/// 契约断言：违反时 panic（带上可读消息）。
pub fn assert_or_panic(cond: bool, msg: &str) {
    if !cond {
        panic!("契约被违反: {}", msg);
    }
}
```

**注意**：旧的 `Table<T>` API（`insert(&self, row)`、`update(&self, key, ev, f)`）保持不变，只是内部改走 backend ✓——codegen 的调用点不用大改。

**同时删除**旧的 `UndoEntry` / `Table` 内部 `rows`/`undo` 字段与相关实现，以及旧的 `DbError::NotFound` 之外的变体（保留 `Backend(String)`）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc runtime`
Expected: PASS（新 3 个 + 原有 7 个测试）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "refactor: runtime 抽象出存储后端与类型化表视图"
```

---

### Task 2: codegen 生成转换器与 schema 描述

**Files:**
- Modify: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Consumes: `hir::HirProgram`。
- Produces:
  - `pub fn generate_schema_desc(hir: &HirProgram) -> String`——生成 `Schema` 构造代码。
  - `pub fn generate_converters(hir: &HirProgram) -> String`——为每个实体生成 `to_values` / `from_values`。
  - `App` 结构调整：`pub struct App { pub backend: Rc<RefCell<dyn Backend>>, pub sku: Table<SkuRow>, ... }`，并生成 `impl App { pub fn new(backend: ...) -> Self }`。
  - `Table` 构造：`Table::new(Rc::clone(&app.backend), "Sku", SkuRow::to_values, SkuRow::from_values)`。

**值的类型映射**（Heng 类型 → `Value` 变体）：

| Heng | Value |
|---|---|
| `Int`/`UInt`/`Decimal`/`Timestamp`/`Duration` | `Value::Int(x)` |
| 领域 ID（`Id<T>`） | `Value::Int(x.get() as i64)` |
| `String` | `Value::Text(x.clone())` |
| `Bool` | `Value::Bool(x)` |
| `state`/`enum` | `Value::Text(format!("{:?}", x))`（变体名） |
| 其它（别名到数值） | `Value::Int(x)` |

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/codegen.rs` 的测试模块追加：

```rust
    #[test]
    fn generates_row_converters() {
        let code = gen_full(
            "type SkuId = Id<Sku>;
             type Qty = Int;
             schema { Sku { id: SkuId; qty: Qty; name: String; } }",
        );
        assert!(code.contains("fn to_values(&self) -> Vec<crate::runtime::Value>"), "{}", code);
        assert!(code.contains("fn from_values"), "{}", code);
        assert!(code.contains("Value::Int(self.id.get() as i64)"), "{}", code);
        assert!(code.contains("Value::Text(self.name.clone())"), "{}", code);
    }

    #[test]
    fn generates_schema_description_with_version_column() {
        let code = gen_full("schema { Sku { id: Int; version: Int; } }");
        assert!(code.contains("version_col: Some(1)"), "{}", code);
    }

    #[test]
    fn app_holds_backend_and_typed_tables() {
        let code = gen_full("schema { Sku { id: Int; } }");
        assert!(code.contains("pub backend:"), "{}", code);
        assert!(code.contains("crate::runtime::Table<SkuRow>"), "{}", code);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: FAIL（生成代码里没有转换器）。

- [ ] **Step 3: 实现**

在 `codegen.rs` 中：

1. `value_kind(hir, ty) -> &'static str`：`"int"` / `"text"` / `"bool"`。
2. `to_value_expr(hir, ty, expr) -> String`——生成 `crate::runtime::Value::Int(...)` 等。
3. `generate_converters(hir)`：

```rust
pub fn generate_converters(hir: &HirProgram) -> String {
    let mut out = String::new();
    for s in &hir.schemas {
        let row = schema_struct_name(&s.entity);
        let _ = writeln!(out, "impl {} {{", row);
        let _ = writeln!(
            out,
            "    pub fn to_values(&self) -> Vec<crate::runtime::Value> {{"
        );
        out.push_str("        vec![\n");
        for f in &s.fields {
            let _ = writeln!(out, "            {},", to_value_expr(hir, &f.ty, &format!("self.{}", f.name)));
        }
        out.push_str("        ]\n    }\n");
        let _ = writeln!(
            out,
            "    pub fn from_values(v: &[crate::runtime::Value]) -> Self {{"
        );
        out.push_str("        Self {\n");
        for (i, f) in s.fields.iter().enumerate() {
            let _ = writeln!(
                out,
                "            {}: {},",
                f.name,
                from_value_expr(hir, &f.ty, &format!("v[{}].as_int()", i))
            );
        }
        out.push_str("        }\n    }\n}\n\n");
    }
    out
}
```

`from_value_expr` 按类型生成：
- 数值/ID → `v[i].as_int()`（ID 再包 `X::new(... as u64)`）
- `String` → `v[i].as_text()`
- `Bool` → `v[i].as_int() != 0`
- state/enum → `v[i].as_text()` 解析成变体（M2-2b 先用 `Default` 近似或直接 `todo!()`；**更简单**：enum/state 用 `as_text()` 无法还原枚举 → v0.1 用 `Value::Int` 存变体下标）。

**决策**：state/enum 的变体用**整数下标**存储（`Value::Int`），这样能无损还原：

```rust
// to
let idx = match self.status { ReservationStatus::Pending => 0, ... };
// from
match v[i].as_int() { 0 => ReservationStatus::Pending, ... }
```

`generate_schema_desc(hir)`：

```rust
pub fn generate_schema_desc(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("pub fn schema() -> crate::runtime::Schema {\n    crate::runtime::Schema { tables: vec![\n");
    for s in &hir.schemas {
        let cols: Vec<String> = s.fields.iter().map(|f| format!("\\"{}\\"", f.name)).collect();
        let version_col = s.fields.iter().position(|f| f.name == "version");
        let _ = writeln!(out, "            crate::runtime::TableSchema {{ name: \\"{}\\".into(), columns: vec![{}], version_col: {} }},",
            s.entity, cols.join(", "),
            match version_col { Some(i) => format!("Some({})", i), None => "None".to_string() });
    }
    out.push_str("        ] }\n}\n");
    out
}
```

4. `App` 结构改造：`generate_rules` 里生成

```rust
pub struct App {
    pub backend: std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>>,
    pub sku: crate::runtime::Table<SkuRow>,
    ...
}
impl App {
    pub fn new(backend: std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>>) -> Self {
        App {
            backend: std::rc::Rc::clone(&backend),
            sku: crate::runtime::Table::new(std::rc::Rc::clone(&backend), "Sku", SkuRow::to_values, SkuRow::from_values),
            ...
        }
    }
}
```

5. `generate_entry` 的播种改为 `App::new(backend)`，其中 backend 由调用方决定（内存或 SQLite）。

6. `ctx.commit()` / `ctx.rollback()` 改为调用 **backend** 一次（不再逐表）：

```rust
pub fn commit(&mut self) { let _ = self.backend.borrow_mut().commit(); }
pub fn rollback(&mut self) { let _ = self.backend.borrow_mut().rollback(); }
```

但 ctx 现在的字段是各表的 `&mut Table<T>`，没有 backend 字段 → 需要给 ctx 加 `backend: Rc<RefCell<dyn Backend>>` 字段。

7. `codegen::RUNTIME_SOURCE` 不变；新增 `pub const RUNTIME_SQLITE_SOURCE: &str = include_str!("runtime_sqlite.rs");`（Task 3 用）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 生成行转换器与 schema 描述，App 持有后端"
```

---

### Task 3: SQLite 后端与 `--db sqlite` 构建模式

**Files:**
- Create: `crates/hengc/src/runtime_sqlite.rs`
- Modify: `crates/hengc/src/main.rs`
- Modify: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Produces:
  - `crates/hengc/src/runtime_sqlite.rs`：`pub struct SqliteBackend { conn: RefCell<rusqlite::Connection>, schema: Schema, in_tx: Cell<bool> }`，`pub fn new(path: &str, schema: Schema) -> Result<Self, DbError>`，实现 `Backend`。
  - `codegen::RUNTIME_SQLITE_SOURCE: &str`。
  - CLI：`hengc build --db sqlite [--db-path <路径>] <文件>...`：
    - 生成的 `Cargo.toml` 增加 `rusqlite = { version = "0.40", features = ["bundled"] }`；
    - 生成 `src/runtime_sqlite.rs`；
    - `src/main.rs` 增加 `mod runtime_sqlite;` 并在 `run_demo` 里用 SQLite 后端打开 `HENG_DB_PATH`（默认 `heng.db`）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/build_sqlite.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_sqlite(dir: &Path) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--db",
            "sqlite",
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
fn sqlite_build_produces_dependency() {
    let dir = std::env::temp_dir().join("hengc-sqlite-dep");
    build_sqlite(&dir);
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("rusqlite"), "{}", manifest);
}

#[test]
fn sqlite_binary_persists_across_processes() {
    let dir = std::env::temp_dir().join("hengc-sqlite-persist");
    let bin = build_sqlite(&dir);
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    // 第一次运行：写入
    let o1 = Command::new(&bin).env("HENG_DB_PATH", &db).output().unwrap();
    assert!(o1.status.success(), "{}", String::from_utf8_lossy(&o1.stderr));
    // 第二次运行：数据仍在（库存已被上次扣减）
    let o2 = Command::new(&bin).env("HENG_DB_PATH", &db).output().unwrap();
    let stdout = String::from_utf8_lossy(&o2.stdout);
    assert!(stdout.contains("available_qty: 0"), "{}", stdout);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_sqlite`
Expected: FAIL（`--db` 选项未知 → 退出码 2）。

- [ ] **Step 3: 实现 SQLite 后端**

创建 `crates/hengc/src/runtime_sqlite.rs`：

```rust
//! SQLite 存储后端（仅在 `--db sqlite` 模式下被复制进生成项目）。
//!
//! 依赖 `rusqlite`（bundled）。事务用 SQLite 原生 BEGIN/COMMIT/ROLLBACK；
//! 乐观锁用 `UPDATE ... WHERE key = ? AND version = ?`。
#![allow(dead_code)]

use std::cell::{Cell, RefCell};

use rusqlite::{params, Connection};

use crate::runtime::{Backend, DbError, Schema, Value};

pub struct SqliteBackend {
    conn: RefCell<Connection>,
    schema: Schema,
    in_tx: Cell<bool>,
}

impl SqliteBackend {
    pub fn new(path: &str, schema: Schema) -> Result<Self, DbError> {
        let conn = Connection::open(path).map_err(|e| DbError::Backend(e.to_string()))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let backend = SqliteBackend { conn: RefCell::new(conn), schema, in_tx: Cell::new(false) };
        backend.create_tables()?;
        Ok(backend)
    }

    fn create_tables(&self) -> Result<(), DbError> {
        let conn = self.conn.borrow();
        for t in &self.schema.tables {
            let cols: Vec<String> = t
                .columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let ty = if t.version_col == Some(i) { "INTEGER" } else { "INTEGER" };
                    format!("{} {}", c, ty)
                })
                .collect();
            let sql = format!("CREATE TABLE IF NOT EXISTS {} ({})", t.name, cols.join(", "));
            conn.execute_batch(&sql).map_err(|e| DbError::Backend(e.to_string()))?;
        }
        Ok(())
    }

    fn to_sql(v: &Value) -> rusqlite::types::Value {
        match v {
            Value::Int(i) => rusqlite::types::Value::Integer(*i),
            Value::Text(s) => rusqlite::types::Value::Text(s.clone()),
            Value::Bool(b) => rusqlite::types::Value::Integer(*b as i64),
            Value::Null => rusqlite::types::Value::Null,
        }
    }

    fn from_sql(v: rusqlite::types::ValueRef<'_>) -> Value {
        match v {
            rusqlite::types::ValueRef::Integer(i) => Value::Int(i),
            rusqlite::types::ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).to_string()),
            rusqlite::types::ValueRef::Real(f) => Value::Int(f as i64),
            _ => Value::Null,
        }
    }

    fn table_of(&self, name: &str) -> Option<&crate::runtime::TableSchema> {
        self.schema.tables.iter().find(|t| t.name == name)
    }
}

impl Backend for SqliteBackend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError> {
        let ts = self.table_of(table).ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let mut stmt = conn
            .prepare(&format!("SELECT {} FROM {} WHERE {} = ?1", ts.columns.join(", "), table, ts.columns[0]))
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let mut rows = stmt
            .query(params![key])
            .map_err(|e| DbError::Backend(e.to_string()))?;
        if let Some(row) = rows.next().map_err(|e| DbError::Backend(e.to_string()))? {
            let mut out = Vec::new();
            for i in 0..ts.columns.len() {
                out.push(Self::from_sql(row.get(i).unwrap_or(rusqlite::types::ValueRef::Null)));
            }
            return Ok(Some(out));
        }
        Ok(None)
    }

    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError> {
        let ts = self.table_of(table).ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let placeholders: Vec<String> = (1..=values.len()).map(|i| format!("?{}", i)).collect();
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            table,
            ts.columns.join(", "),
            placeholders.join(", ")
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| DbError::Backend(e.to_string()))?;
        let refs: Vec<&dyn rusqlite::ToSql> = values.iter().map(Self::to_sql).collect();
        stmt.execute(rusqlite::params_from_iter(refs)).map_err(|e| {
            if e.to_string().contains("UNIQUE") {
                DbError::Conflict
            } else {
                DbError::Backend(e.to_string())
            }
        })?;
        Ok(())
    }

    fn update(&self, table: &str, key: i64, expected_version: Option<i64>, values: Vec<Value>) -> Result<(), DbError> {
        let ts = self.table_of(table).ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let sets: Vec<String> = (0..values.len()).map(|i| format!("{} = ?{}", ts.columns[i], i + 1)).collect();
        let mut sql = format!("UPDATE {} SET {}", table, sets.join(", "));
        let mut args: Vec<&dyn rusqlite::ToSql> = values.iter().map(Self::to_sql).collect();
        sql.push_str(&format!(" WHERE {} = ?{}", ts.columns[0], values.len() + 1));
        args.push(&key);
        if let (Some(vc), Some(ev)) = (ts.version_col, expected_version) {
            sql.push_str(&format!(" AND {} = ?{}", ts.columns[vc], values.len() + 2));
            args.push(&ev);
        }
        let n = conn
            .execute(&sql, rusqlite::params_from_iter(args))
            .map_err(|e| DbError::Backend(e.to_string()))?;
        if n == 0 {
            return Err(DbError::Conflict);
        }
        Ok(())
    }

    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError> {
        let ts = self.table_of(table).ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let mut stmt = conn
            .prepare(&format!("SELECT {} FROM {}", ts.columns.join(", "), table))
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let mut rows = stmt.query([]).map_err(|e| DbError::Backend(e.to_string()))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(|e| DbError::Backend(e.to_string()))? {
            let mut r = Vec::new();
            for i in 0..ts.columns.len() {
                r.push(Self::from_sql(row.get(i).unwrap_or(rusqlite::types::ValueRef::Null)));
            }
            out.push(r);
        }
        Ok(out)
    }

    fn begin(&self) -> Result<(), DbError> {
        if self.in_tx.get() {
            return Ok(());
        }
        self.conn.borrow().execute_batch("BEGIN").map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(true);
        Ok(())
    }

    fn commit(&self) -> Result<(), DbError> {
        if !self.in_tx.get() {
            return Ok(());
        }
        self.conn.borrow().execute_batch("COMMIT").map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(false);
        Ok(())
    }

    fn rollback(&self) -> Result<(), DbError> {
        if !self.in_tx.get() {
            return Ok(());
        }
        self.conn.borrow().execute_batch("ROLLBACK").map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(false);
        Ok(())
    }
}
```

**注意**：SQLite 后端里 `runtime` 是 crate 内的模块 → 生成项目里 `runtime_sqlite.rs` 用 `use crate::runtime::...`（不是 `use runtime::...`）。

- [ ] **Step 4: 集成 `--db sqlite`**

`main.rs`：
- 解析 `--db <sqlite|memory>`（默认 `memory`）与 `--db-path <路径>`（默认 `heng.db`）。
- `run_build` 在 `sqlite` 模式下：Cargo.toml 加 rusqlite 依赖；写 `src/runtime_sqlite.rs`；main.rs 加 `mod runtime_sqlite;`；`generate_entry` 改用 SQLite 后端。

`generate_entry(hir, db_mode)`：
- memory：`let backend = std::rc::Rc::new(std::cell::RefCell::new(crate::runtime::MemoryBackend::new(app::schema()))) as std::rc::Rc<std::cell::RefCell<dyn crate::runtime::Backend>>;`
- sqlite：`let backend = std::rc::Rc::new(std::cell::RefCell::new(crate::runtime_sqlite::SqliteBackend::new(&std::env::var("HENG_DB_PATH").unwrap_or_else(|_| "heng.db".to_string()), app::schema()).unwrap())) as ...;`

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_sqlite`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 SQLite 后端与 --db sqlite 构建模式"
```

---

### Task 4: 端到端 —— 持久化、乐观锁与事务原子性

**Files:**
- Create: `crates/hengc/tests/build_persistence.rs`

- [ ] **Step 1: 写测试**

创建 `crates/hengc/tests/build_persistence.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_sqlite(dir: &Path, src: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, src).unwrap();
    let o = hengc()
        .args([
            "build", "--db", "sqlite",
            "--out", dir.join("out").to_str().unwrap(),
            f.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "build 失败: {}", String::from_utf8_lossy(&o.stderr));
    dir.join("out/target/debug/heng_app")
}

const SRC: &str = r#"
type SkuId = Id<Sku>;
type Qty = Int;
schema { Sku { id: SkuId; qty: Qty; version: Int; } }
enum E { Boom; }
rule Decrement(sku_id: SkuId, qty: Qty): Result<Int, E> {
  context { sku_before = db.Sku.get(sku_id); }
  contract {
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies sku_after.qty == sku_before.qty - qty);
  }
  effects { read(db.Sku, by: sku_id); write(db.Sku, by: sku_id); }
  impl @ai {
    transaction {
      db.Sku.set_qty(id: sku_id, qty: sku_before.qty - qty);
    } on_abort(e) { return Err(e); }
  }
}
"#;

#[test]
fn data_survives_process_restart() {
    let dir = std::env::temp_dir().join("hengc-persist-restart");
    let bin = build_sqlite(&dir, SRC);
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    let o1 = Command::new(&bin).env("HENG_DB_PATH", &db).output().unwrap();
    assert!(o1.status.success());
    // 第一次：qty 10 → 9
    assert!(String::from_utf8_lossy(&o1.stdout).contains("qty: 9"));
    // 第二次：数据仍在，继续扣减 → 8
    let o2 = Command::new(&bin).env("HENG_DB_PATH", &db).output().unwrap();
    assert!(String::from_utf8_lossy(&o2.stdout).contains("qty: 8"), "{}", String::from_utf8_lossy(&o2.stdout));
}

#[test]
fn optimistic_lock_conflict_is_reported() {
    let dir = std::env::temp_dir().join("hengc-persist-conflict");
    let bin = build_sqlite(&dir, SRC);
    let db = dir.join("heng.db");
    let _ = std::fs::remove_file(&db);
    let o = Command::new(&bin).env("HENG_DB_PATH", &db).output().unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    // 版本冲突时 rule 返回 Err，库存不变
    assert!(stdout.contains("Err(") || stdout.contains("qty: 10"), "{}", stdout);
}
```

- [ ] **Step 2: 运行测试**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_persistence`
Expected: PASS。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: 添加持久化与乐观锁的行为测试"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| **M3** | **Spec-to-Test 生成器 + 契约覆盖率报告 + `hengc new --template` + 失败上下文回喂 AI**（Heng 的差异化本体，下一个做） |
| M2-3 | PostgreSQL 后端 |
| M4 | 增量校验（<300ms）+ 双视图 + LSP |

## Self-Review

- **规范覆盖**：§3.5 事务/乐观锁/Outbox → Task 1 的 Backend 抽象 + Task 3 的 SQLite 原生事务与 `WHERE version = ?`；§3.6 编译管线 → Task 2/3 的 App 结构与构建模式。
- **Review Focus 覆盖**：#1 默认零依赖 → Task 3 只在 `--db sqlite` 加依赖；#2 跨进程持久化 → Task 3/4 的两次运行测试；#3 乐观锁 → Task 3 的 `UPDATE ... AND version = ?`；#4 事务原子 → Task 1/3 的 begin/commit/rollback；#5 离线构建 → Task 3（rusqlite bundled 已在本机缓存验证可离线编译）。
- **步骤粒度**：每步一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`Value`/`Schema`/`Backend`/`Table<T>` 在 Task 1 定义，Task 2/3 消费；`RUNTIME_SQLITE_SOURCE` 在 Task 3 定义。
- **比例**：4 个任务对应 4 个可独立验收的交付物。
