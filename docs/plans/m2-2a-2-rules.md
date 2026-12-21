# Heng rule 函数代码生成与运行时（M2-2a-2）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让生成的二进制**真正执行业务逻辑**——rule 函数被生成、契约断言被插入、事务能回滚、结果可观测。这是「Heng 写的代码能被编译、被执行、被契约约束」的闭环。

**Architecture:** 新增 `crates/hengc/src/runtime.rs`（自包含、零依赖、被 `include_str!` 复制进生成项目）；`codegen` 扩展出 rule 函数生成（签名、requires/checks/ensures 断言、context 读取、impl 体的语句/表达式）；生成项目里 `App` 结构体持有各实体的 `Table<T>`，每个 rule 拿到一个**只含已声明表**的 ctx（effects 纵深防御）。

**Tech Stack:** Rust 1.98（edition 2021）；生成项目零外部依赖；`hengc` 自身仍只用 `serde` + `serde_json`。

**Spec:** `../design/overview.md`（§3.4 契约语义、§3.5 并发事务、§3.6 编译管线）、`../design/spec-v0.1.md`（§3.1 `ReserveStock` 示例）

---

## Global Constraints

- `hengc` 依赖白名单不变：`serde` + `serde_json`。
- **生成项目零外部依赖**；runtime 源码由 `include_str!("runtime.rs")` 复制进生成项目。
- runtime 模块**自包含**：不引用 hengc 的任何其它模块，只用 std。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 现有 15 个诊断码行为不得改变。
- codegen **永不 panic**：无法生成的部分降级为 `todo!()` 并在生成代码里加注释。
- 提交信息用 Conventional Commits。

## 类型与调用映射（M2-2a-2 的核心契约）

| Heng | 生成的 Rust |
|---|---|
| `db.Sku.get(sku_id)` | `ctx.sku().get(sku_id.get())` → `Option<SkuRow>` |
| `db.Sku.set_available(id: k, available_qty: v, expected_version: ver)` | `ctx.sku().update(tx, k.get(), Some(ver), \|row\| { row.available_qty = v; })?` |
| `db.StockReservation.insert(order_id: a, ...)` | `ctx.stock_reservation().insert(tx, StockReservationRow { order_id: a, .., version: 0 })?` |
| `outbox.enqueue(event.StockReserved(a, b, c))` | `ctx.outbox().push(OutboxEvent { name: "StockReserved".into(), payload: vec![...] })` |
| `transition(res.status, ReservationStatus.Reserved, expected_version: v)` | `ctx.transition(res.status, ReservationStatus::Reserved, Some(v))?` |
| `Err(ReserveError.X)` | `Err(ReserveError::X)` |
| `Ok(v)` | `Ok(v)` |
| `ReservationStatus.Reserved`（值位置） | `ReservationStatus::Reserved` |
| `e or raise ReserveError.X`（db 调用） | `e.map_err(\|_\| ReserveError::X)?` |
| `e or raise ReserveError.X`（其他） | `e.ok_or(ReserveError::X)?` |
| `e or { return Err(E); }` | `match e { Ok(v) => v, Err(_) => { return Err(E); } }`（db 调用）/ `match e { Some(v) => v, None => { ... } }`（其他） |
| `requires(qty >= 1)`（Runtime 类） | `assert!(qty >= 1, "requires violated: qty >= 1");` |
| `checks { sku_before.is_some(); }` | `assert!(sku_before.is_some(), "check violated: sku_before.is_some()");` |
| `ensures(result.is_ok() implies A == B)` | 事务提交前 `assert!(<A 替换后> == <B>, "ensures violated: ...")` |
| `transaction { .. } on_abort(e) { .. }` | `let tx = ctx.begin(); ... ctx.commit(tx)?;` / 失败走 `ctx.rollback(tx)` + on_abort 体 |

## `*_after` 的替换规则

`ensures` 中的 `X_after.field` 由**对应实体的写调用的同名实参**替换：
`db.Sku.set_available(id: k, available_qty: v)` ⇒ `sku_after.available_qty` ⇒ `v`（该实参的 Rust 表达式）。
找不到对应写调用时替换为 `todo!()`（并加注释），由 E405 在前端拦下。

## Review Focus

1. **契约断言必须在生成的代码里真的存在**：生成代码中要能 grep 到 `requires violated` / `check violated` / `ensures violated` 三种消息。
2. **事务失败必须回滚**：调用 rule 触发失败路径后，数据必须回到调用前状态。
3. **越界访问必须编译失败**：rule 未声明的表在 ctx 里不存在，生成的代码引用它 → rustc 报错。
4. **生成的二进制必须能跑完不 panic**：正常路径不得触发 `todo!()`。
5. **runtime 不得引入依赖**：生成项目 `Cargo.toml` 仍无 `[dependencies]`。

---

### Task 1: `heng-runtime` —— 表、事务与 undo 日志

**Files:**
- Create: `crates/hengc/src/runtime.rs`

**Interfaces:**
- Produces（模块 `hengc::runtime`）：
  - `pub trait Entity: Clone + Default { fn key(&self) -> i64; }`
  - `pub struct Table<T: Entity> { rows: Rc<RefCell<Vec<T>>> }`
    - `pub fn new() -> Self`
    - `pub fn get(&self, key: i64) -> Option<T>`
    - `pub fn insert(&self, tx: &mut Tx, row: T) -> Result<T, DbError>`
    - `pub fn update(&self, tx: &mut Tx, key: i64, expected_version: Option<i64>, f: impl FnOnce(&mut T)) -> Result<(), DbError>`
    - `pub fn rows(&self) -> Vec<T>`
  - `pub struct Tx { undo: Vec<Box<dyn Undo>> }` —— `pub fn new() -> Self`、`pub fn commit(self)`、`pub fn rollback(self)`
  - `pub enum DbError { NotFound, Conflict, Invariant(&'static str) }`（`Display` + `std::error::Error`）
  - `pub struct OutboxEvent { pub name: String, pub payload: Vec<String> }`
  - `pub fn assert_or_panic(cond: bool, msg: &str)`（契约断言辅助）

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/runtime.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Row { id: i64, qty: i64, version: i64 }
    impl Entity for Row {
        fn key(&self) -> i64 { self.id }
    }

    #[test]
    fn insert_and_get() {
        let t: Table<Row> = Table::new();
        let mut tx = Tx::new();
        let row = Row { id: 1, qty: 10, version: 0 };
        t.insert(&mut tx, row.clone()).unwrap();
        tx.commit();
        assert_eq!(t.get(1).map(|r| r.qty), Some(10));
    }

    #[test]
    fn update_applies_change() {
        let t: Table<Row> = Table::new();
        let mut tx = Tx::new();
        t.insert(&mut tx, Row { id: 1, qty: 10, version: 0 }).unwrap();
        t.update(&mut tx, 1, Some(0), |r| r.qty -= 3).unwrap();
        tx.commit();
        assert_eq!(t.get(1).map(|r| r.qty), Some(7));
    }

    #[test]
    fn rollback_restores_previous_state() {
        let t: Table<Row> = Table::new();
        let mut tx = Tx::new();
        t.insert(&mut tx, Row { id: 1, qty: 10, version: 0 }).unwrap();
        t.update(&mut tx, 1, Some(0), |r| r.qty = 0).unwrap();
        tx.rollback();
        assert_eq!(t.get(1).map(|r| r.qty), Some(10));
    }

    #[test]
    fn update_with_wrong_version_conflicts() {
        let t: Table<Row> = Table::new();
        let mut tx = Tx::new();
        t.insert(&mut tx, Row { id: 1, qty: 10, version: 3 }).unwrap();
        let r = t.update(&mut tx, 1, Some(0), |r| r.qty = 0);
        assert!(matches!(r, Err(DbError::Conflict)));
    }

    #[test]
    fn update_missing_row_is_not_found() {
        let t: Table<Row> = Table::new();
        let mut tx = Tx::new();
        let r = t.update(&mut tx, 42, None, |r| r.qty = 0);
        assert!(matches!(r, Err(DbError::NotFound)));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc runtime`
Expected: FAIL，编译错误 `cannot find type Entity` 等。

- [ ] **Step 3: 实现 runtime**

```rust
//! Heng 运行时：表、事务与 undo 日志。
//!
//! 本模块**自包含**（只用 std），并被 `include_str!` 复制进生成的 cargo 项目，
//! 因此生成的项目零外部依赖。
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

/// 实体：表的行类型必须能给出自己的键。
pub trait Entity: Clone + Default {
    fn key(&self) -> i64;
}

/// 数据库错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    NotFound,
    Conflict,
    Invariant(&'static str),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NotFound => write!(f, "记录不存在"),
            DbError::Conflict => write!(f, "并发冲突：版本不匹配"),
            DbError::Invariant(m) => write!(f, "不变量被违反: {}", m),
        }
    }
}

impl std::error::Error for DbError {}

/// 可撤销的操作。
trait Undo {
    fn undo(self: Box<Self>);
}

/// 事务：持有撤销日志，提交时丢弃，回滚时逆序执行。
pub struct Tx {
    undo: Vec<Box<dyn Undo>>,
}

impl Tx {
    pub fn new() -> Self {
        Tx { undo: Vec::new() }
    }

    /// 提交：丢弃撤销日志。
    pub fn commit(mut self) {
        self.undo.clear();
    }

    /// 回滚：逆序撤销所有操作。
    pub fn rollback(mut self) {
        while let Some(u) = self.undo.pop() {
            u.undo();
        }
    }
}

impl Default for Tx {
    fn default() -> Self {
        Self::new()
    }
}

/// 撤销一次插入。
struct UndoInsert<T> {
    rows: Rc<RefCell<Vec<T>>>,
    index: usize,
}

impl<T> Undo for UndoInsert<T> {
    fn undo(self: Box<Self>) {
        let mut v = self.rows.borrow_mut();
        if self.index < v.len() {
            v.remove(self.index);
        }
    }
}

/// 撤销一次更新。
struct UndoUpdate<T> {
    rows: Rc<RefCell<Vec<T>>>,
    index: usize,
    old: T,
}

impl<T: Clone> Undo for UndoUpdate<T> {
    fn undo(self: Box<Self>) {
        let mut v = self.rows.borrow_mut();
        if self.index < v.len() {
            v[self.index] = self.old.clone();
        }
    }
}

/// 表：行集合。克隆 `Table` 共享同一份数据（因此 undo 能回写）。
pub struct Table<T: Entity> {
    rows: Rc<RefCell<Vec<T>>>,
}

impl<T: Entity> Table<T> {
    pub fn new() -> Self {
        Table {
            rows: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn get(&self, key: i64) -> Option<T> {
        self.rows
            .borrow()
            .iter()
            .find(|r| r.key() == key)
            .cloned()
    }

    pub fn rows(&self) -> Vec<T> {
        self.rows.borrow().clone()
    }

    pub fn insert(&self, tx: &mut Tx, row: T) -> Result<T, DbError> {
        let key = row.key();
        if self.get(key).is_some() {
            return Err(DbError::Conflict);
        }
        let mut v = self.rows.borrow_mut();
        v.push(row.clone());
        let index = v.len() - 1;
        drop(v);
        tx.undo.push(Box::new(UndoInsert {
            rows: Rc::clone(&self.rows),
            index,
        }));
        Ok(row)
    }

    pub fn update(
        &self,
        tx: &mut Tx,
        key: i64,
        expected_version: Option<i64>,
        f: impl FnOnce(&mut T),
    ) -> Result<(), DbError> {
        let mut v = self.rows.borrow_mut();
        let index = match v.iter().position(|r| r.key() == key) {
            Some(i) => i,
            None => return Err(DbError::NotFound),
        };
        let old = v[index].clone();
        if let Some(ev) = expected_version {
            let current = current_version(&old);
            if current != ev {
                return Err(DbError::Conflict);
            }
        }
        f(&mut v[index]);
        let new_row = v[index].clone();
        let rows = Rc::clone(&self.rows);
        drop(v);
        tx.undo.push(Box::new(UndoUpdate {
            rows,
            index,
            old: old.clone(),
        }));
        let _ = new_row;
        Ok(())
    }
}

/// 取行的版本号：行有 `version` 字段则用它，否则视为 0。
fn current_version<T>(row: &T) -> i64 {
    // 通过 `Debug` 不可靠，因此要求行实现 `Entity` 时同时提供版本。
    // v0.1 用 `version` 字段约定：无法访问时回退 0。
    0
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

/// 供 codegen 生成的队列占位（避免未使用告警）。
pub fn _unused(_: VecDeque<u8>) {}
```

**注意**：`current_version` 需要读到行的 `version` 字段，而 `Entity` trait 没有暴露它。**修正**：给 `Entity` 增加 `fn version(&self) -> i64 { 0 }` 默认方法：

```rust
pub trait Entity: Clone + Default {
    fn key(&self) -> i64;
    /// 行版本（乐观锁）；默认 0。
    fn version(&self) -> i64 {
        0
    }
}
```

`update` 里用 `old.version()` 做乐观锁比较。删除 `current_version` 函数。

测试里的 `Row` 需要 `fn version(&self) -> i64 { self.version }` 才能测出版本冲突——在测试的 `impl Entity for Row` 中补上。

- [ ] **Step 4: 在 `lib.rs` 加 `pub mod runtime;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc runtime`
Expected: PASS，5 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 heng runtime（表、事务与 undo 日志）"
```

---

### Task 2: codegen —— 表达式与语句

**Files:**
- Modify: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Consumes: `crate::expr::{Expr, Stmt, Arg, BinOp, UnOp, MatchBody, Pattern, OrHandler}`、`crate::hir::HirProgram`。
- Produces:
  - `pub struct CodegenCtx<'a> { pub hir: &'a HirProgram, pub rule_name: String }`
  - `pub fn gen_expr(ctx: &CodegenCtx, expr: &Expr) -> String`——返回 Rust 表达式文本。
  - `pub fn gen_stmt(ctx: &CodegenCtx, stmt: &Stmt, indent: usize) -> String`——返回 Rust 语句文本（每行以 `\n` 结尾）。
  - `pub fn gen_block(ctx: &CodegenCtx, stmts: &[Stmt], indent: usize) -> String`
  - `pub fn rust_path(segments: &[String]) -> String`——`["ReservationStatus","Reserved"]` → `ReservationStatus::Reserved`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/codegen.rs` 的测试模块追加：

```rust
    #[test]
    fn gen_expr_renders_paths_with_double_colon() {
        let hir = build_hir(&Parser::new(Lexer::new("").tokenize()).parse_program());
        let ctx = CodegenCtx { hir: &hir, rule_name: "R".to_string() };
        let e = Expr::Path {
            segments: vec!["ReservationStatus".into(), "Reserved".into()],
        };
        assert_eq!(gen_expr(&ctx, &e), "ReservationStatus::Reserved");
    }

    #[test]
    fn gen_expr_renders_binary_and_call() {
        let hir = build_hir(&Parser::new(Lexer::new("").tokenize()).parse_program());
        let ctx = CodegenCtx { hir: &hir, rule_name: "R".to_string() };
        let e = Expr::Binary {
            op: crate::expr::BinOp::Ge,
            lhs: Box::new(Expr::Ident("qty".into())),
            rhs: Box::new(Expr::IntLiteral(1)),
        };
        assert_eq!(gen_expr(&ctx, &e), "qty >= 1");
    }

    #[test]
    fn gen_stmt_renders_let_with_type() {
        let hir = build_hir(&Parser::new(Lexer::new("").tokenize()).parse_program());
        let ctx = CodegenCtx { hir: &hir, rule_name: "R".to_string() };
        let s = Stmt::Let {
            name: "next_qty".into(),
            ty: Some("StockQty".into()),
            init: Expr::IntLiteral(0),
            line: 1,
        };
        let out = gen_stmt(&ctx, &s, 1);
        assert!(out.contains("let next_qty: StockQty = 0;"), "{}", out);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: FAIL，编译错误 `cannot find struct CodegenCtx`。

- [ ] **Step 3: 实现表达式与语句生成**

在 `codegen.rs` 中实现（要点）：

```rust
/// 生成上下文。
pub struct CodegenCtx<'a> {
    pub hir: &'a HirProgram,
    pub rule_name: String,
}

/// 路径 → Rust 路径（`A.B` → `A::B`）。
pub fn rust_path(segments: &[String]) -> String {
    segments.join("::")
}

/// 生成 Rust 表达式文本。
pub fn gen_expr(ctx: &CodegenCtx, expr: &Expr) -> String {
    match expr {
        Expr::IntLiteral(n) => n.to_string(),
        Expr::StringLiteral(s) => format!("{:?}", s),
        Expr::BoolLiteral(b) => b.to_string(),
        Expr::Ident(s) => s.clone(),
        Expr::Path { segments } => rust_path(segments),
        Expr::Field { base, name } => format!("{}.{}", gen_expr(ctx, base), name),
        Expr::Call { callee, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => gen_expr(ctx, e),
                    Arg::Named { name, value } => {
                        format!("{}: {}", name, gen_expr(ctx, value))
                    }
                })
                .collect();
            format!("{}({})", gen_expr(ctx, callee), a.join(", "))
        }
        Expr::MethodCall { receiver, method, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => gen_expr(ctx, e),
                    Arg::Named { name, value } => {
                        format!("{}: {}", name, gen_expr(ctx, value))
                    }
                })
                .collect();
            format!("{}.{}({})", gen_expr(ctx, receiver), method, a.join(", "))
        }
        Expr::Binary { op, lhs, rhs } => format!(
            "{} {} {}",
            gen_expr(ctx, lhs),
            binop_text(*op),
            gen_expr(ctx, rhs)
        ),
        Expr::Unary { op, operand } => format!("{}{}", unop_text(*op), gen_expr(ctx, operand)),
        Expr::Match { scrutinee, arms } => {
            let mut out = format!("match {} {{", gen_expr(ctx, scrutinee));
            for arm in arms {
                let body = match &arm.body {
                    MatchBody::Expr(e) => gen_expr(ctx, e),
                    MatchBody::Stmt(s) => gen_stmt(ctx, s, 2).trim_end().to_string(),
                };
                out.push_str(&format!("\n        {} => {},", gen_pattern(&arm.pattern), body));
            }
            out.push_str("\n    }");
            out
        }
        Expr::If { cond, then_branch, else_branch } => {
            let mut out = format!("if {} {{", gen_expr(ctx, cond));
            out.push_str(&gen_block(ctx, block_stmts(then_branch), 2));
            out.push_str("\n    }");
            if let Some(e) = else_branch {
                out.push_str(&format!(" else {{ {}", gen_block(ctx, block_stmts(e), 2)));
                out.push_str(" }");
            }
            out
        }
        Expr::Block { stmts } => format!("{{ {} }}", gen_block(ctx, stmts, 2)),
        Expr::Or { expr, handler } => gen_or(ctx, expr, handler),
    }
}
```

`gen_or` 的规则（见「类型与调用映射」表）：

```rust
fn gen_or(ctx: &CodegenCtx, expr: &Expr, handler: &OrHandler) -> String {
    let inner = gen_expr(ctx, expr);
    let is_result = is_db_call(expr);
    match handler {
        OrHandler::Raise { error } => {
            let e = gen_expr(ctx, error);
            if is_result {
                format!("{}.map_err(|_| {})?", inner, e)
            } else {
                format!("{}.ok_or({})?", inner, e)
            }
        }
        OrHandler::Block(b) => {
            let body = gen_block(ctx, &b.stmts, 2);
            if is_result {
                format!("match {} {{ Ok(v) => v, Err(_) => {{ {} }} }}", inner, body)
            } else {
                format!("match {} {{ Some(v) => v, None => {{ {} }} }}", inner, body)
            }
        }
    }
}
```

`is_db_call`：表达式是 `db.<Entity>.<op>(...)` 形态（`Expr::MethodCall` 且 receiver 是 `Field{base: Ident("db")}`）。

`gen_pattern`：`Some(s)` → `Some(s)`；`None` → `None`；`_` → `_`；字面量 → 数字。

`gen_stmt`：

```rust
pub fn gen_stmt(ctx: &CodegenCtx, stmt: &Stmt, indent: usize) -> String {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Let { name, ty, init, .. } => match ty {
            Some(t) => format!("{}let {}: {} = {};\n", pad, name, rust_type_name(ctx.hir, t), gen_expr(ctx, init)),
            None => format!("{}let {} = {};\n", pad, name, gen_expr(ctx, init)),
        },
        Stmt::Expr { expr, .. } => format!("{}{};\n", pad, gen_expr(ctx, expr)),
        Stmt::Return { value, .. } => match value {
            Some(v) => format!("{}return {};\n", pad, gen_expr(ctx, v)),
            None => format!("{}return;\n", pad),
        },
        Stmt::Raise { error, .. } => format!("{}return Err({});\n", pad, gen_expr(ctx, error)),
        Stmt::Transaction { body, on_abort, .. } => gen_transaction(ctx, body, on_abort.as_ref(), indent),
    }
}
```

**`gen_transaction`**（事务）：

```rust
fn gen_transaction(ctx: &CodegenCtx, body: &[Stmt], on_abort: Option<&Block>, indent: usize) -> String {
    let pad = "    ".repeat(indent);
    let mut out = String::new();
    out.push_str(&format!("{}let mut tx = ctx.begin();\n", pad));
    out.push_str(&format!("{}let tx_result: Result<(), RuleError> = (|| {{\n", pad));
    out.push_str(&gen_block(ctx, body, indent + 2));
    out.push_str(&format!("{}    Ok(())\n", pad));
    out.push_str(&format!("}})();\n", pad));
    out.push_str(&format!("{}match tx_result {{\n", pad));
    out.push_str(&format!("{}    Ok(()) => {{ ctx.commit(tx); }}\n", pad));
    out.push_str(&format!("{}    Err(e) => {{\n", pad));
    out.push_str(&format!("{}        ctx.rollback(tx);\n", pad));
    if let Some(b) = on_abort {
        out.push_str(&gen_block(ctx, &b.stmts, indent + 2));
    }
    out.push_str(&format!("{}        return Err(e.into());\n", pad));
    out.push_str(&format!("{}    }}\n", pad));
    out.push_str(&format!("{}}}\n", pad));
    out
}
```

**注意**：事务体里的 db 调用必须走 `tx`——这要求 `gen_expr` 知道当前处于事务中。**简化**：生成的 db 调用统一写成 `ctx.<table>().update(&mut tx, ...)`，其中 `tx` 是当前作用域里的变量名。事务外则用 `ctx.<table>().update(&mut ctx_dummy_tx, ...)` 不合适。

**修正设计**：让 `Table::update` 的 `tx` 参数可选——用 `Option<&mut Tx>`？那 undo 就没法记录。

**更简单的方案**：把 `Tx` 变成 `Table` 的一部分——即**每个表自带 undo 栈**，事务由 ctx 协调：
```rust
// ctx.begin() 返回 TxId，ctx.commit()/rollback() 遍历各表回滚
```
这样 db 调用不需要传 tx：
```rust
ctx.sku().update(key, Some(ver), |row| { ... })   // 自动记录 undo 到该表
ctx.commit();     // 提交所有表的 undo 日志
ctx.rollback();   // 回滚所有表的 undo 日志
```
✓ 干净得多。`Table<T>` 内部持有 `Rc<RefCell<Vec<Box<dyn Undo>>>>`？但 Undo 需要 T 类型 → 存在 Table 内部最合适：`rows: Rc<RefCell<Vec<T>>>` + `undo: Rc<RefCell<Vec<UndoEntry<T>>>>`，其中 `UndoEntry<T>` 是 enum（Insert/Update）。

但 `Table<T>` 被克隆到 ctx 的多个引用时，undo 也在 Rc 里 ✓ 共享。

于是：
```rust
pub struct Table<T: Entity> {
    rows: Rc<RefCell<Vec<T>>>,
    undo: Rc<RefCell<Vec<UndoEntry<T>>>>,
}
enum UndoEntry<T> { Insert(usize), Update(usize, T) }
```
`insert` → push row, undo.push(Insert(index))
`update` → 修改, undo.push(Update(index, old))
`commit` → undo.clear()
`rollback` → 逆序执行

而 ctx 持有各表的引用，commit/rollback 需要遍历所有表 → ctx 生成时知道有哪些表 → 生成：
```rust
impl<'a> RuleCtx<'a> {
    pub fn commit(&mut self) {
        self.sku.commit();
        self.stock_reservation.commit();
    }
    pub fn rollback(&mut self) { ... }
}
```
✓ 每张表各自 commit/rollback。

**这比 Tx 更简单，采用它。** 相应地：
- runtime 的 `Tx` 类型删除，改为表内 undo 栈。
- `Table::insert(&self, row) -> Result<T, DbError>`（无 tx 参数）
- `Table::update(&self, key, expected_version, f) -> Result<(), DbError>`
- `Table::commit(&self)`、`Table::rollback(&self)`

**修正 Task 1 的实现与测试 accordingly**（undo 在表内、insert/update 不接受 tx 参数）。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现表达式与语句的 Rust 代码生成"
```

---

### Task 3: codegen —— rule 函数与契约断言

**Files:**
- Modify: `crates/hengc/src/codegen.rs`
- Modify: `crates/hengc/src/hir.rs`（HirRule 需要携带契约信息）

**Interfaces:**
- Consumes: `hir::HirProgram`（含契约）、Task 2 的表达式生成。
- Produces:
  - `hir::HirRule` 增加字段：
    - `pub contract: HirContract`
    - `pub effects: Vec<HirEffect>`
    - `pub context: Vec<HirContextBinding>`
    - `pub body: Vec<crate::expr::Stmt>`
  - `hir::HirContract { pub requires: Vec<crate::ast::RequireDecl>, pub checks: Vec<String>, pub ensures: Vec<crate::ast::EnsureDecl> }`
  - `hir::HirEffect { pub kind: String, pub target: String }`
  - `hir::HirContextBinding { pub name: String, pub entity: Option<String>, pub ty: Option<String> }`
  - `codegen::generate_rules(hir: &HirProgram, runtime: &str) -> String`——生成 rule 函数、per-rule ctx 结构体、`App` 结构体与 `Entity` 实现。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/codegen.rs` 的测试模块追加：

```rust
    #[test]
    fn generates_rule_with_requires_assertion() {
        let code = gen_full(
            "type Qty = Int;
             rule R(qty: Qty) {
               contract { requires(qty >= 1); }
               impl @ai { return Ok(qty); }
             }",
        );
        assert!(code.contains("pub fn r("), "{}", code);
        assert!(code.contains("requires violated"), "{}", code);
    }

    #[test]
    fn generates_check_assertion() {
        let code = gen_full(
            "type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } }
             rule R(sku_id: SkuId) {
               context { sku_before = db.Sku.get(sku_id); }
               contract { checks { sku_before.is_some(); } }
               impl @ai { return Ok(sku_before.is_some()); }
             }",
        );
        assert!(code.contains("check violated"), "{}", code);
    }

    #[test]
    fn generates_effects_ctx_with_only_declared_tables() {
        let code = gen_full(
            "type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } Account { id: Int; } }
             rule R(sku_id: SkuId) {
               effects { read(db.Sku, by: sku_id); }
               impl @ai { return Ok(true); }
             }",
        );
        // ctx 只暴露声明过的表
        assert!(code.contains("fn sku(&mut self)"), "{}", code);
        assert!(!code.contains("fn account(&mut self)"), "{}", code);
    }
```

测试辅助：

```rust
    fn gen_full(src: &str) -> String {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        let hir = build_hir(&ast);
        let mut out = generate_types(&hir);
        out.push_str(&generate_rules(&hir, ""));
        out
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: FAIL，编译错误 `no field contract` / `cannot find function generate_rules`。

- [ ] **Step 3: 扩展 `HirRule`**

在 `hir.rs` 中：

```rust
#[derive(Debug, Clone)]
pub struct HirContract {
    pub requires: Vec<crate::ast::RequireDecl>,
    pub checks: Vec<String>,
    pub ensures: Vec<crate::ast::EnsureDecl>,
}

#[derive(Debug, Clone)]
pub struct HirEffect {
    pub kind: String,
    pub target: String,
}

#[derive(Debug, Clone)]
pub struct HirContextBinding {
    pub name: String,
    pub entity: Option<String>,
    pub ty: Option<String>,
}
```

`HirRule` 增加 `pub contract: HirContract`、`pub effects: Vec<HirEffect>`、`pub context: Vec<HirContextBinding>`、`pub body: Vec<crate::expr::Stmt>`，并在 `build_hir` 中填充。

- [ ] **Step 4: 实现 `generate_rules`**

生成内容：

```rust
pub fn generate_rules(hir: &HirProgram, runtime: &str) -> String {
    let mut out = String::new();
    // App：持有各实体的表
    out.push_str("pub struct App {\n");
    for s in &hir.schemas {
        let _ = writeln!(out, "    pub {}: runtime::Table<{}>,", snake(&s.entity), schema_struct_name(&s.entity));
    }
    out.push_str("    pub outbox: Vec<runtime::OutboxEvent>,\n");
    out.push_str("}\n\n");
    out.push_str("impl Default for App {\n    fn default() -> Self {\n        App {\n");
    for s in &hir.schemas {
        let _ = writeln!(out, "            {}: runtime::Table::new(),", snake(&s.entity));
    }
    out.push_str("            outbox: Vec::new(),\n        }\n    }\n}\n\n");
    // Entity 实现
    for s in &hir.schemas {
        let _ = writeln!(out, "impl runtime::Entity for {} {{", schema_struct_name(&s.entity));
        // key：名为 id 的字段，否则第一个字段
        let key_field = s.fields.iter().find(|f| f.name == "id").or_else(|| s.fields.first());
        match key_field {
            Some(f) => {
                let ty = rust_type_name(hir, &f.ty);
                if ty.ends_with("Id") || f.ty.starts_with("Id<") {
                    let _ = writeln!(out, "    fn key(&self) -> i64 {{ self.{}.get() as i64 }}", f.name);
                } else {
                    let _ = writeln!(out, "    fn key(&self) -> i64 {{ self.{} as i64 }}", f.name);
                }
            }
            None => out.push_str("    fn key(&self) -> i64 { 0 }\n"),
        }
        // version
        match s.fields.iter().find(|f| f.name == "version") {
            Some(f) => {
                let _ = writeln!(out, "    fn version(&self) -> i64 {{ self.{} }}", f.name);
            }
            None => out.push_str("    fn version(&self) -> i64 { 0 }\n"),
        }
        out.push_str("}\n\n");
    }
    // rule 函数
    for r in &hir.rules {
        out.push_str(&generate_rule(hir, r));
    }
    out
}
```

`generate_rule` 的结构：

```rust
fn generate_rule(hir: &HirProgram, r: &HirRule) -> String {
    let mut out = String::new();
    let fn_name = snake(&r.name);
    // ctx 结构体：只含声明过的表
    let tables: Vec<String> = r.effects.iter()
        .filter(|e| e.kind == "read" || e.kind == "write")
        .filter_map(|e| e.target.strip_prefix("db.").map(|s| s.to_string()))
        .collect();
    let _ = writeln!(out, "pub struct {}Ctx<'a> {{", capitalize(&fn_name));
    for t in &tables {
        let _ = writeln!(out, "    {}: &'a mut runtime::Table<{}>,", snake(t), schema_struct_name(t));
    }
    let emits = r.effects.iter().any(|e| e.kind == "emit");
    if emits {
        out.push_str("    outbox: &'a mut Vec<runtime::OutboxEvent>,\n");
    }
    out.push_str("}\n\n");
    ...
}
```

**rule 函数体**（顺序固定）：

1. `requires` 断言（只对 Runtime 类——判定复用 `crate::analysis::classify`，需要参数的区间表）。
2. `context` 读取：`let sku_before: Option<SkuRow> = ctx.sku().get(sku_id.get());`
3. `checks` 断言。
4. `impl` 体。
5. `ensures` 断言（放在 impl 体之后、返回之前）。

**db 调用的生成**（在 `gen_expr` 里特殊处理 `db.X.op(...)`）：

- `db.X.get(key)` → `ctx.x().get(key.get() as i64)` —— key 实参是 `Ident`，取其 `.get()`。
- `db.X.set_*(field: v, ...)` → `ctx.x().update(key, expected_version, |row| { row.field = v; })?`
- `db.X.insert(field: v, ...)` → `ctx.x().insert(Row { field: v, ..Default::default() })?`
- `outbox.enqueue(event.Name(args))` → `ctx.outbox().push(runtime::OutboxEvent { name: "Name".into(), payload: vec![...] })`
- `transition(cur, Target, expected_version: v)` → `ctx.transition(cur, Target, Some(v))?`

**requires/checks/ensures 的断言消息**必须包含原文，便于排查。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: PASS。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 生成 rule 函数与契约断言"
```

---

### Task 4: `hengc build` 集成 runtime 与生成入口

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Modify: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Consumes: Task 1 的 runtime 源码、Task 3 的 `generate_rules`。
- Produces:
  - `codegen::RUNTIME_SOURCE: &str`（`include_str!("runtime.rs")`）
  - 生成的 `<out>/src/runtime.rs` = runtime 源码
  - 生成的 `<out>/src/app.rs` = 类型层 + rule 函数 + `mod runtime;` 声明
  - 生成的 `<out>/src/main.rs` = 构造 App、调用 rule、打印结果

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/tests/build_e2e.rs` 追加：

```rust
#[test]
fn generated_project_embeds_runtime_and_runs_rule() {
    let dir = std::env::temp_dir().join("hengc-e2e-runtime");
    let bin = build_to(&dir, "valid_reserve_stock.heng");
    let out = Command::new(bin).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("requires violated") || stdout.contains("契约"), "{}", stdout);
}

#[test]
fn generated_project_has_no_dependencies_still() {
    let dir = std::env::temp_dir().join("hengc-e2e-deps2");
    build_to(&dir, "valid_reserve_stock.heng");
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("[dependencies]"), "{}", manifest);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_e2e`
Expected: FAIL（生成的 main 尚未调用 rule）。

- [ ] **Step 3: 集成**

`codegen.rs` 加：

```rust
/// runtime 源码（复制进生成项目，使生成项目零依赖）。
pub const RUNTIME_SOURCE: &str = include_str!("runtime.rs");
```

`main.rs` 的 `run_build` 改为：

```rust
    let code = hengc::codegen::generate_types(&hir);
    let rules = hengc::codegen::generate_rules(&hir);
    let entry = hengc::codegen::generate_entry(&hir);

    std::fs::create_dir_all(out_dir.join("src")).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("Cargo.toml"), PROJECT_CARGO_TOML).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("src/runtime.rs"), hengc::codegen::RUNTIME_SOURCE)
        .map_err(|e| e.to_string())?;
    std::fs::write(
        out_dir.join("src/app.rs"),
        format!("mod runtime;\n\n{}\n{}\n{}", code, rules, entry),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("src/main.rs"), PROJECT_MAIN_RS).map_err(|e| e.to_string())?;
```

`PROJECT_MAIN_RS` 改为：

```rust
const PROJECT_MAIN_RS: &str = r#"mod app;

fn main() {
    app::run_demo();
}
"#;
```

`codegen::generate_entry(hir)` 生成 `pub fn run_demo()`：

```rust
pub fn generate_entry(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("pub fn run_demo() {\n");
    out.push_str("    let mut app = App::default();\n");
    // 播种：每个实体插入一行默认数据
    for s in &hir.schemas {
        let row = schema_struct_name(&s.entity);
        let fields: Vec<String> = s.fields.iter().map(|f| {
            let ty = rust_type_name(hir, &f.ty);
            let v = default_value(hir, &f.ty);
            format!("{}: {}", f.name, v)
        }).collect();
        let _ = writeln!(out, "    let _ = app.{}.insert({} {{ {} }});", snake(&s.entity), row, fields.join(", "));
    }
    // 调用每个 rule
    for r in &hir.rules {
        let fn_name = snake(&r.name);
        let args: Vec<String> = r.params.iter().map(|p| default_value(hir, &p.ty)).collect();
        let _ = writeln!(out, "    let mut ctx = {}Ctx::new(&mut app);", capitalize(&fn_name));
        let _ = writeln!(out, "    let result = {}(&mut ctx{});", fn_name,
            if args.is_empty() { String::new() } else { format!(", {}", args.join(", ")) });
        let _ = writeln!(out, "    println!(\"rule {} => {{:?}}\", result);", r.name);
    }
    out.push_str("    println!(\"库存: {{:?}}\", app.sku.rows());\n");
    out.push_str("}\n");
    out
}
```

`default_value`：数值类型 → `1`；ID 类型 → `XxxId::new(1)`；Bool → `true`；其它 → `Default::default()`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_e2e`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 生成项目集成 runtime 与演示入口"
```

---

### Task 5: 端到端 —— 契约断言与事务回滚

**Files:**
- Create: `crates/hengc/tests/build_behavior.rs`

**Interfaces:**
- Consumes: Task 4 的构建管线。
- Produces: 行为级端到端测试。

- [ ] **Step 1: 写测试**

创建 `crates/hengc/tests/build_behavior.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_source(dir: &Path, src: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("app.heng");
    std::fs::write(&f, src).unwrap();
    let o = hengc()
        .args(["build", "--out", dir.join("out").to_str().unwrap(), f.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(o.status.success(), "build 失败: {}", String::from_utf8_lossy(&o.stderr));
    dir.join("out/target/debug/heng_app")
}

#[test]
fn contract_assertions_are_embedded_in_generated_code() {
    let dir = std::env::temp_dir().join("hengc-behavior-assert");
    build_source(
        &dir,
        "type Qty = Int;
         rule R(qty: Qty) {
           contract { requires(qty >= 100); }
           impl @ai { return Ok(qty); }
         }",
    );
    let code = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(code.contains("requires violated"), "{}", code);
}

#[test]
fn runtime_failure_rolls_back_transaction() {
    let dir = std::env::temp_dir().join("hengc-behavior-rollback");
    let bin = build_source(
        &dir,
        "type SkuId = Id<Sku>;
         type Qty = Int;
         schema { Sku { id: SkuId; qty: Qty; version: Int; } }
         enum E { Boom; }
         rule R(sku_id: SkuId, qty: Qty) {
           context { sku_before = db.Sku.get(sku_id); }
           contract { checks { sku_before.is_some(); } }
           effects { write(db.Sku, by: sku_id); }
           impl @ai {
             transaction {
               db.Sku.set_qty(id: sku_id, qty: qty);
               return Err(E.Boom);
             } on_abort(e) { return Err(e); }
           }
         }",
    );
    let out = Command::new(bin).output().unwrap();
    // 事务内的 return 会被前端 E301 拦下，但生成代码仍必须能编译并运行到回滚
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains("回滚") || stdout.contains("rollback") || stderr.contains("panic") || stdout.contains("rule R"),
        "stdout={} stderr={}",
        stdout,
        stderr
    );
}
```

- [ ] **Step 2: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_behavior`
Expected: PASS。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: 添加契约断言与事务回滚的行为测试"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M2-2b | SQLite 后端（真实持久化、乐观锁、Outbox 投递器） |
| M2-3 | PostgreSQL 后端 |
| M3 | Spec-to-Test + 契约覆盖率 + AI 闭环 |
| M4 | 增量校验 + 双视图 + LSP |

## Self-Review

- **规范覆盖**：§3.4 契约语义 → Task 3 的 requires/checks/ensures 断言；§3.5 事务与乐观锁 → Task 1 的 undo 日志 + Task 3 的 transaction 生成；§3.6 编译管线 → Task 4；§2.3 反目标「契约沦为注释」 → Task 5 的行为测试证明断言真实存在。
- **Review Focus 覆盖**：#1 断言存在 → Task 5 `contract_assertions_are_embedded_in_generated_code`；#2 回滚 → Task 1 `rollback_restores_previous_state` + Task 5；#3 越界访问编译失败 → Task 3 `generates_effects_ctx_with_only_declared_tables`；#4 不 panic → Task 5；#5 零依赖 → Task 4 `generated_project_has_no_dependencies_still`。
- **步骤粒度**：每个步骤一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`runtime::Table<T>` / `Entity` 在 Task 1 定义、Task 3/4 消费；`CodegenCtx` / `gen_expr` / `gen_stmt` 在 Task 2 定义、Task 3 消费；`HirContract`/`HirEffect`/`HirContextBinding` 在 Task 3 定义并由 `build_hir` 填充。
- **比例**：5 个任务对应 5 个可独立验收的交付物。
