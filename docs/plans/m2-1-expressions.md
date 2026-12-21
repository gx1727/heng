# Heng 语句与表达式层（M2-1）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `impl` 体从「token 扫描」升级为**结构化 AST**（语句 + 表达式），并让全部静态检查改用 AST 推断，为 Rust 代码生成（M2-2）铺路。

**Architecture:** 新增 `ast::expr` 模块定义表达式/语句节点；`parser` 新增优先级爬升的表达式解析器与语句解析器；`rule` 的 `impl` 块由 `Vec<Token>` 改为 `Vec<Stmt>`；`checks/*` 的信息抽取（写调用、跃迁、事务、outbox）全部改为遍历 AST，不再扫描 token。**现有 108 个测试是回归网**，任何行为变化都会被立刻发现。

**Tech Stack:** Rust 1.98（edition 2021）、cargo workspace；不新增第三方依赖。

**Spec:** `../design/overview.md`（§3.1 不可变数据模型、§3.4 契约语义）、`../design/spec-v0.1.md`（§3.1 `ReserveStock` 完整示例——本计划的语法覆盖面以它为准）

---

## Global Constraints

- 依赖白名单不变：`serde` + `serde_json`。**不得**引入任何新 crate（本计划不碰 DB / codegen）。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- **不新增诊断码**：本计划只做重构与能力扩展，现有 13+2=15 个诊断码的行为**必须逐条保持不变**（由现有测试锁定）。
- 解析器**永不 panic**：畸形输入必须安全跳过或安全终止（由 `tests/robustness.rs` 锁定）。
- 提交信息用 Conventional Commits。
- 工作区根目录：`/home/bgxs/work/heng`。

## 本计划覆盖的语言子集

以规范 §3.1 的 `ReserveStock` 示例为准，恰好覆盖：

| 构造 | 例子 |
|---|---|
| `let`（含类型标注） | `let next_qty: StockQty = sku.available_qty.checked_sub(qty) or { ... };` |
| `match` | `match (sku_before) { Some(s) => s, None => return Err(...), };` |
| `return` | `return Err(ReserveError.SkuNotFound);` |
| `or raise E` | `db.Sku.set_available(...) or raise ReserveError.Conflict;` |
| `or { ... }` | `... .checked_sub(qty) or { return Err(...); };` |
| `transaction` / `on_abort` | `transaction { ... } on_abort(err) { return Err(err); }` |
| 字段访问 | `sku.available_qty`、`res.status` |
| 方法调用 | `sku.available_qty.checked_sub(qty)`、`db.Sku.set_available(...)` |
| 具名实参 | `expected_version: sku.version` |
| 路径 | `ReservationStatus.Reserved`、`ReserveError.Conflict` |
| 字面量 | 整数、字符串、布尔 |

**不在本计划范围**（M2-2 需要时再扩）：`while` / `for` 循环、泛型函数调用、闭包、字符串插值、`if` 作为表达式。

## Review Focus

1. **`or raise` 不得被当成普通调用参数**：`db.X.f(...) or raise E;` 是一条语句，`raise` 不属于 `f` 的实参——若解析错，E201 的行号与参数会全错。
2. **`match` 分支里的 `return` 必须能穿透到外层函数**：`None => return Err(...)` 的 `return` 属于 rule，不属于 match 表达式。
3. **具名实参的顺序无关**：`expected_version: v` 与 `v` 混排时都要正确归属。
4. **`transaction` 块内不得出现 `return`**（E301）——但 `on_abort` 体内的 `return` 属于 on_abort，不算事务内的 return。
5. **解析失败不得静默吞掉整条 rule**：某个 `impl` 体解析不了时，rule 仍应保留（名字、effects、contract 等），只是 impl 为空。

---

## File Structure

```
crates/hengc/src/
├── ast.rs              # 修改：RuleDecl.impl_body 改为 Vec<Stmt>；ContractDecl 等不变
├── expr.rs             # 新增：Expr / Stmt / Pattern / Arg / BinOp / UnOp 等节点定义
├── parser.rs           # 修改：新增 expr_parser + stmt_parser；rule 解析接入
├── checks/
│   ├── effects.rs      # 修改：改为遍历 AST 抽取写调用
│   ├── transaction.rs  # 修改：改为遍历 AST 抽取事务块
│   ├── state.rs        # 修改：改为遍历 AST 抽取 transition 调用
│   └── contract.rs     # 修改：E402 的方法名来源改为 AST
└── ...
```

---

### Task 1: 表达式与语句 AST 定义

**Files:**
- Create: `crates/hengc/src/expr.rs`
- Modify: `crates/hengc/src/ast.rs`（`RuleDecl.impl_body: Vec<Stmt>`）
- Modify: `crates/hengc/src/lib.rs`

**Interfaces:**
- Consumes: 无。
- Produces（`hengc::expr`）:
  - `pub enum Expr { IntLiteral(i64), StringLiteral(String), BoolLiteral(bool), Path { segments: Vec<String> }, Ident(String), Field { base: Box<Expr>, name: String }, Call { callee: Box<Expr>, args: Vec<Arg> }, MethodCall { receiver: Box<Expr>, method: String, args: Vec<Arg> }, Binary { op: BinOp, lhs: Box<Expr>, rhs: Box<Expr> }, Unary { op: UnOp, operand: Box<Expr> }, Match { scrutinee: Box<Expr>, arms: Vec<MatchArm> }, If { cond: Box<Expr>, then_branch: Box<Expr>, else_branch: Option<Box<Expr>> }, Block { stmts: Vec<Stmt> }, Or { expr: Box<Expr>, handler: OrHandler } }`
  - `pub enum Arg { Positional(Expr), Named { name: String, value: Expr } }`
  - `pub enum OrHandler { Raise { error: Box<Expr> }, Block(Block) }`
  - `pub struct Block { pub stmts: Vec<Stmt> }`
  - `pub struct MatchArm { pub pattern: Pattern, pub body: MatchBody }`
  - `pub enum MatchBody { Expr(Expr), Stmt(Stmt) }`——match 分支体既可能是表达式（`Some(s) => s`），也可能是语句（`None => return Err(...)`）
  - `pub enum Pattern { Wildcard, Binding(String), IntLiteral(i64), Variant { path: Vec<String>, binding: Option<String> } }`
  - `pub enum BinOp { Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge, And, Or }`
  - `pub enum UnOp { Neg, Not }`
  - `pub enum Stmt { Let { name: String, ty: Option<String>, init: Expr, line: usize }, Expr { expr: Expr, line: usize }, Return { value: Option<Expr>, line: usize }, Raise { error: Expr, line: usize }, Transaction { body: Vec<Stmt>, on_abort: Option<Block>, line: usize } }`
  - `Expr::path(&self) -> Option<&[String]>` 辅助：若表达式是路径（`a.b.c`），返回各段。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/expr.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expr_path_extracts_segments() {
        let e = Expr::Path {
            segments: vec!["ReservationStatus".into(), "Reserved".into()],
        };
        assert_eq!(e.path(), Some(&["ReservationStatus".to_string(), "Reserved".to_string()][..]));
    }

    #[test]
    fn expr_path_is_none_for_non_path() {
        assert!(Expr::Ident("x".into()).path().is_none());
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc expr`
Expected: FAIL，编译错误 `cannot find module expr`（未在 lib.rs 声明）。

- [ ] **Step 3: 实现 `expr.rs`**

```rust
//! Heng 的表达式与语句 AST。
//!
//! v0.1 的表达式是「无副作用语义的纯结构」：调用、方法调用、字段访问等
//! 的**副作用语义**由 `effects` 白名单在检查期判定，AST 本身只描述结构。

/// 表达式。
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    IntLiteral(i64),
    StringLiteral(String),
    BoolLiteral(bool),
    /// 路径：`ReservationStatus.Reserved`、`ReserveError.Conflict`。
    Path { segments: Vec<String> },
    /// 裸标识符。
    Ident(String),
    /// 字段访问：`base.name`。
    Field { base: Box<Expr>, name: String },
    /// 函数调用。
    Call { callee: Box<Expr>, args: Vec<Arg> },
    /// 方法调用：`receiver.method(args)`。
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Arg>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Unary { op: UnOp, operand: Box<Expr> },
    /// `match (scrutinee) { pattern => body, ... }`
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    /// `if cond { ... } else { ... }`（作为表达式）。
    If {
        cond: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Option<Box<Expr>>,
    },
    /// 语句块。
    Block { stmts: Vec<Stmt> },
    /// `expr or raise E` / `expr or { ... }` —— 错误传播。
    Or { expr: Box<Expr>, handler: OrHandler },
}

impl Expr {
    /// 若本表达式是路径，返回路径各段。
    pub fn path(&self) -> Option<&[String]> {
        match self {
            Expr::Path { segments } => Some(segments),
            _ => None,
        }
    }
}

/// 调用实参。
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Positional(Expr),
    Named { name: String, value: Expr },
}

/// `or` 的处理分支。
#[derive(Debug, Clone, PartialEq)]
pub enum OrHandler {
    /// `or raise E`
    Raise { error: Box<Expr> },
    /// `or { ... }`
    Block(Block),
}

/// 语句块。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

/// `match` 分支。
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: MatchBody,
}

/// match 分支体：表达式或语句。
#[derive(Debug, Clone, PartialEq)]
pub enum MatchBody {
    Expr(Expr),
    Stmt(Stmt),
}

/// `match` 模式。
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// `_`
    Wildcard,
    /// 裸绑定：`s`
    Binding(String),
    /// 整数字面量。
    IntLiteral(i64),
    /// 变体：`Some(s)` / `None`
    Variant { path: Vec<String>, binding: Option<String> },
}

/// 二元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// 一元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

/// 语句。
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `let name[: Type] = init;`
    Let {
        name: String,
        ty: Option<String>,
        init: Expr,
        line: usize,
    },
    /// 表达式语句。
    Expr { expr: Expr, line: usize },
    /// `return [value];`
    Return { value: Option<Expr>, line: usize },
    /// `raise E;`
    Raise { error: Expr, line: usize },
    /// `transaction { ... } on_abort(..) { ... }`
    Transaction {
        body: Vec<Stmt>,
        on_abort: Option<Block>,
        line: usize,
    },
}
```

- [ ] **Step 4: 接入 `ast.rs` 与 `lib.rs`**

`ast.rs` 中：
- `use crate::expr::Stmt;`
- `RuleDecl` 的 `impl` 字段改为 `pub impl_body: Vec<Stmt>,`（替换原 `pub impl_tokens: Vec<Token>,`——该字段当前不存在，确认后按实际字段名替换）
- 删除 `RuleDecl` 中不再需要的 `transitions` / `db_writes` / `outbox_calls` / `transactions` 四个字段（这些信息改为从 `impl_body` 推导）——**注意：这会破坏 Task 5 之前的检查器，因此本任务只做「加字段、不删字段」，删除留到 Task 5**。

**修正**：本任务只做「新增 `impl_body` 字段 + 新增 expr 模块」，**不删任何现有字段**。Task 5 再统一迁移。

`lib.rs` 加入 `pub mod expr;`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc expr`
Expected: PASS，2 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 定义表达式与语句 AST"
```

---

### Task 2: 表达式解析器

**Files:**
- Modify: `crates/hengc/src/parser.rs`

**Interfaces:**
- Consumes: Task 1 的 `Expr` / `Arg` / `BinOp` / `UnOp`。
- Produces:
  - `Parser::parse_expr(&mut self) -> Option<Expr>`（`pub`，供测试与语句解析调用）
  - `Parser::parse_expr_prec(&mut self, min_prec: u8) -> Option<Expr>`（内部使用）
  - `pub fn expr_precedence(op: BinOp) -> u8`（优先级表，供测试锁定）

**优先级表（低 → 高）**：

| 运算符 | 优先级 |
|---|---|
| `\|\|` | 1 |
| `&&` | 2 |
| `==` `!=` | 3 |
| `<` `<=` `>` `>=` | 4 |
| `+` `-` | 5 |
| `*` `/` `%` | 6 |
| 一元 `-` `!` | 7 |
| 后缀（调用、成员访问） | 8 |

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 的测试模块追加：

```rust
    #[test]
    fn parses_arithmetic_with_precedence() {
        let mut p = Parser::new(Lexer::new("1 + 2 * 3").tokenize());
        let e = p.parse_expr().expect("应解析出表达式");
        // 期望 1 + (2 * 3)
        match e {
            Expr::Binary { op, lhs, rhs } => {
                assert_eq!(op, BinOp::Add);
                assert!(matches!(*lhs, Expr::IntLiteral(1)));
                assert!(matches!(*rhs, Expr::Binary { op: BinOp::Mul, .. }));
            }
            other => panic!("期望 Binary, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_field_and_method_call() {
        let mut p = Parser::new(Lexer::new("sku.available_qty.checked_sub(qty)").tokenize());
        let e = p.parse_expr().expect("应解析出表达式");
        match e {
            Expr::MethodCall { receiver, method, args } => {
                assert_eq!(method, "checked_sub");
                assert_eq!(args.len(), 1);
                assert!(matches!(*receiver, Expr::Field { .. }));
            }
            other => panic!("期望 MethodCall, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_named_arguments() {
        let mut p = Parser::new(Lexer::new("f(a, key: v)").tokenize());
        let e = p.parse_expr().expect("应解析出表达式");
        match e {
            Expr::Call { args, .. } => {
                assert_eq!(args.len(), 2);
                match &args[1] {
                    Arg::Named { name, .. } => assert_eq!(name, "key"),
                    other => panic!("期望具名实参, 得到 {:?}", other),
                }
            }
            other => panic!("期望 Call, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_path_with_multiple_segments() {
        let mut p = Parser::new(Lexer::new("ReservationStatus.Reserved").tokenize());
        let e = p.parse_expr().expect("应解析出表达式");
        assert_eq!(
            e.path(),
            Some(&["ReservationStatus".to_string(), "Reserved".to_string()][..])
        );
    }

    #[test]
    fn parses_unary_minus_on_literal() {
        let mut p = Parser::new(Lexer::new("-1").tokenize());
        let e = p.parse_expr().expect("应解析出表达式");
        match e {
            Expr::Unary { op, operand } => {
                assert_eq!(op, UnOp::Neg);
                assert!(matches!(*operand, Expr::IntLiteral(1)));
            }
            other => panic!("期望 Unary, 得到 {:?}", other),
        }
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，编译错误 `no method named parse_expr`。

- [ ] **Step 3: 实现表达式解析器**

在 `parser.rs` 中新增：

```rust
    /// 解析一个表达式（最低优先级）。
    pub fn parse_expr(&mut self) -> Option<Expr> {
        self.parse_expr_prec(1)
    }

    /// 按优先级爬升解析表达式。
    fn parse_expr_prec(&mut self, min_prec: u8) -> Option<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let (op, prec) = match self.peek_binop() {
                Some(v) => v,
                None => break,
            };
            if prec < min_prec {
                break;
            }
            self.bump();
            let rhs = self.parse_expr_prec(prec + 1)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Some(lhs)
    }

    /// 查看当前位置是否为二元运算符。
    fn peek_binop(&self) -> Option<(BinOp, u8)> {
        match &self.peek().kind {
            TokenKind::OrOr => Some((BinOp::Or, 1)),
            TokenKind::AndAnd => Some((BinOp::And, 2)),
            TokenKind::EqEq => Some((BinOp::Eq, 3)),
            TokenKind::Ne => Some((BinOp::Ne, 3)),
            TokenKind::Lt => Some((BinOp::Lt, 4)),
            TokenKind::Le => Some((BinOp::Le, 4)),
            TokenKind::Gt => Some((BinOp::Gt, 4)),
            TokenKind::Ge => Some((BinOp::Ge, 4)),
            TokenKind::Plus => Some((BinOp::Add, 5)),
            TokenKind::Minus => Some((BinOp::Sub, 5)),
            TokenKind::Star => Some((BinOp::Mul, 6)),
            TokenKind::Slash => Some((BinOp::Div, 6)),
            TokenKind::Percent => Some((BinOp::Rem, 6)),
            _ => None,
        }
    }

    /// 解析一元表达式与后缀（调用、字段访问）。
    fn parse_unary(&mut self) -> Option<Expr> {
        let mut expr = match &self.peek().kind {
            TokenKind::Minus => {
                self.bump();
                let operand = self.parse_unary()?;
                Expr::Unary {
                    op: UnOp::Neg,
                    operand: Box::new(operand),
                }
            }
            TokenKind::Bang => {
                self.bump();
                let operand = self.parse_unary()?;
                Expr::Unary {
                    op: UnOp::Not,
                    operand: Box::new(operand),
                }
            }
            _ => self.parse_primary()?,
        };
        // 后缀循环
        loop {
            match self.peek().kind {
                TokenKind::Dot => {
                    self.bump();
                    let (name, _) = self.expect_ident()?;
                    if matches!(self.peek().kind, TokenKind::LParen) {
                        let args = self.parse_call_args()?;
                        expr = Expr::MethodCall {
                            receiver: Box::new(expr),
                            method: name,
                            args,
                        };
                    } else {
                        expr = Expr::Field {
                            base: Box::new(expr),
                            name,
                        };
                    }
                }
                TokenKind::LParen => {
                    let args = self.parse_call_args()?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                _ => break,
            }
        }
        Some(expr)
    }

    /// 解析调用实参列表（不含外层括号）。
    fn parse_call_args(&mut self) -> Option<Vec<Arg>> {
        self.bump(); // `(`
        let mut args = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::RParen => {
                    self.bump();
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.bump();
                }
                _ => {
                    // 具名实参：`name: value`
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && matches!(self.peek_at(1).kind, TokenKind::Colon)
                    {
                        let (name, _) = self.expect_ident()?;
                        self.bump(); // `:`
                        let value = self.parse_expr()?;
                        args.push(Arg::Named { name, value });
                    } else {
                        let value = self.parse_expr()?;
                        args.push(Arg::Positional(value));
                    }
                }
            }
        }
        Some(args)
    }

    /// 解析基本表达式（字面量、标识符、路径、括号、match、if、块）。
    fn parse_primary(&mut self) -> Option<Expr> {
        match self.peek().kind {
            TokenKind::NumberLit(ref s) => {
                let s = s.clone();
                self.bump();
                Some(Expr::IntLiteral(s.parse::<i64>().ok()?))
            }
            TokenKind::StringLit(ref s) => {
                let s = s.clone();
                self.bump();
                Some(Expr::StringLiteral(s))
            }
            TokenKind::LParen => {
                self.bump();
                let e = self.parse_expr()?;
                if matches!(self.peek().kind, TokenKind::RParen) {
                    self.bump();
                }
                Some(e)
            }
            TokenKind::LBrace => {
                let block = self.parse_block()?;
                Some(Expr::Block { stmts: block.stmts })
            }
            TokenKind::Ident(ref name) => {
                let name = name.clone();
                // 关键字
                match name.as_str() {
                    "true" => {
                        self.bump();
                        return Some(Expr::BoolLiteral(true));
                    }
                    "false" => {
                        self.bump();
                        return Some(Expr::BoolLiteral(false));
                    }
                    "match" => return self.parse_match_expr(),
                    "if" => return self.parse_if_expr(),
                    _ => {}
                }
                self.bump();
                // 路径：`A.B.C`
                if matches!(self.peek().kind, TokenKind::Dot)
                    && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                    && !matches!(self.peek_at(2).kind, TokenKind::LParen)
                {
                    let mut segments = vec![name.clone()];
                    while matches!(self.peek().kind, TokenKind::Dot)
                        && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                    {
                        self.bump();
                        let (seg, _) = self.expect_ident()?;
                        segments.push(seg);
                    }
                    return Some(Expr::Path { segments });
                }
                Some(Expr::Ident(name))
            }
            _ => None,
        }
    }
```

- [ ] **Step 4: `parse_match_expr` 与 `parse_if_expr`**

```rust
    /// 解析 `match (scrutinee) { pattern => body, ... }`。
    fn parse_match_expr(&mut self) -> Option<Expr> {
        self.bump(); // `match`
        let scrutinee = self.parse_expr()?;
        let body = self.collect_brace_block()?;
        let mut arms = Vec::new();
        let mut sub = Parser::new(body);
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            let pattern = sub.parse_pattern()?;
            if matches!(sub.peek().kind, TokenKind::Arrow) {
                sub.bump();
            }
            // 分支体既可能是表达式（`Some(s) => s`），也可能是语句（`None => return Err(...)`）。
            let arm_body = match sub.parse_stmt()? {
                Stmt::Expr { expr, .. } => MatchBody::Expr(expr),
                other => MatchBody::Stmt(other),
            };
            arms.push(MatchArm {
                pattern,
                body: arm_body,
            });
            if matches!(sub.peek().kind, TokenKind::Comma) {
                sub.bump();
            }
        }
        Some(Expr::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        })
    }

    /// 解析模式。
    fn parse_pattern(&mut self) -> Option<Pattern> {
        match &self.peek().kind {
            TokenKind::Ident(ref s) if s == "_" => {
                self.bump();
                Some(Pattern::Wildcard)
            }
            TokenKind::Ident(ref s) => {
                let name = s.clone();
                self.bump();
                if matches!(self.peek().kind, TokenKind::LParen) {
                    self.bump();
                    let mut binding = None;
                    if matches!(&self.peek().kind, TokenKind::Ident(ref s) if s != "None") {
                        let (b, _) = self.expect_ident()?;
                        binding = Some(b);
                    }
                    if matches!(self.peek().kind, TokenKind::RParen) {
                        self.bump();
                    }
                    Some(Pattern::Variant {
                        path: vec![name],
                        binding,
                    })
                } else if name == "None" {
                    Some(Pattern::Variant {
                        path: vec![name],
                        binding: None,
                    })
                } else {
                    Some(Pattern::Binding(name))
                }
            }
            TokenKind::NumberLit(ref s) => {
                let s = s.clone();
                self.bump();
                Some(Pattern::IntLiteral(s.parse::<i64>().ok()?))
            }
            _ => None,
        }
    }

    /// 解析 `if cond { .. } else { .. }` 表达式。
    fn parse_if_expr(&mut self) -> Option<Expr> {
        self.bump(); // `if`
        let cond = self.parse_expr()?;
        let then_branch = self.parse_block()?;
        let mut else_branch = None;
        if self.at_ident("else") {
            self.bump();
            let b = self.parse_block()?;
            else_branch = Some(Box::new(Expr::Block { stmts: b.stmts }));
        }
        Some(Expr::If {
            cond: Box::new(cond),
            then_branch: Box::new(Expr::Block {
                stmts: then_branch.stmts,
            }),
            else_branch,
        })
    }
```

**注意**：`peek_at` 在 Task 1 之前被删除了（clippy 报未使用）。本任务需要它——**重新加回** `fn peek_at(&self, offset: usize) -> &Token`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: PASS（新增 5 个测试 + 既有测试全绿）。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现表达式解析器"
```

---

### Task 3: 语句解析器

**Files:**
- Modify: `crates/hengc/src/parser.rs`

**Interfaces:**
- Consumes: Task 2 的 `parse_expr`。
- Produces:
  - `Parser::parse_block(&mut self) -> Option<Block>`（`pub`）
  - `Parser::parse_stmt(&mut self) -> Option<Stmt>`（`pub`）
  - `Parser::parse_stmt_list(&mut self, tokens: Vec<Token>) -> Vec<Stmt>`（用于解析 impl 体）

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 的测试模块追加：

```rust
    #[test]
    fn parses_let_with_type_annotation() {
        let stmts = parse_stmts("let next_qty: StockQty = sku.available_qty;");
        assert_eq!(stmts.len(), 1);
        match &stmts[0] {
            Stmt::Let { name, ty, .. } => {
                assert_eq!(name, "next_qty");
                assert_eq!(ty.as_deref(), Some("StockQty"));
            }
            other => panic!("期望 Let, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_or_raise_as_expression_statement() {
        let stmts = parse_stmts("db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;");
        assert_eq!(stmts.len(), 1);
        match &stmts[0] {
            Stmt::Expr { expr: Expr::Or { handler, .. }, .. } => {
                assert!(matches!(**handler, OrHandler::Raise { .. }));
            }
            other => panic!("期望 Or 表达式, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_or_block_as_expression_statement() {
        let stmts = parse_stmts("f(x) or { return Err(E); };");
        assert_eq!(stmts.len(), 1);
        match &stmts[0] {
            Stmt::Expr { expr: Expr::Or { handler, .. }, .. } => {
                assert!(matches!(**handler, OrHandler::Block(_)));
            }
            other => panic!("期望 Or 表达式, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_transaction_with_on_abort() {
        let stmts = parse_stmts(
            "transaction { db.Sku.set_x(id: id); } on_abort(err) { return Err(err); }",
        );
        assert_eq!(stmts.len(), 1);
        match &stmts[0] {
            Stmt::Transaction { body, on_abort, .. } => {
                assert_eq!(body.len(), 1);
                assert!(on_abort.is_some());
            }
            other => panic!("期望 Transaction, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_return_statement() {
        let stmts = parse_stmts("return Err(ReserveError.X);");
        assert_eq!(stmts.len(), 1);
        assert!(matches!(&stmts[0], Stmt::Return { .. }));
    }
```

测试辅助函数（放在测试模块内）：

```rust
    fn parse_stmts(src: &str) -> Vec<Stmt> {
        Parser::new(Lexer::new(src).tokenize()).parse_stmt_list(Lexer::new(src).tokenize())
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，编译错误 `no method named parse_stmt_list`。

- [ ] **Step 3: 实现语句解析器**

```rust
    /// 解析 `{ ... }` 语句块。
    pub fn parse_block(&mut self) -> Option<Block> {
        let tokens = self.collect_brace_block()?;
        Some(Block {
            stmts: self.parse_stmt_list(tokens),
        })
    }

    /// 解析一串 token 为语句序列。
    pub fn parse_stmt_list(&mut self, tokens: Vec<Token>) -> Vec<Stmt> {
        let mut sub = Parser::new(tokens);
        let mut out = Vec::new();
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            match sub.parse_stmt() {
                Some(s) => out.push(s),
                None => {
                    // 无法解析：跳过一个 token，避免死循环。
                    sub.bump();
                }
            }
        }
        out
    }

    /// 解析一条语句。
    pub fn parse_stmt(&mut self) -> Option<Stmt> {
        let line = self.peek().line;
        match &self.peek().kind {
            TokenKind::Ident(kw) => {
                let kw = kw.clone();
                match kw.as_str() {
                    "let" => {
                        self.bump();
                        let (name, _) = self.expect_ident()?;
                        let mut ty = None;
                        if matches!(self.peek().kind, TokenKind::Colon) {
                            self.bump();
                            ty = Some(self.read_type_text());
                        }
                        if matches!(self.peek().kind, TokenKind::Equals) {
                            self.bump();
                        }
                        let init = self.parse_expr()?;
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Let { name, ty, init, line })
                    }
                    "return" => {
                        self.bump();
                        let mut value = None;
                        if !matches!(self.peek().kind, TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof)
                        {
                            value = self.parse_expr()?;
                        }
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Return { value, line })
                    }
                    "raise" => {
                        self.bump();
                        let error = self.parse_expr()?;
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Raise { error, line })
                    }
                    "transaction" => {
                        self.bump();
                        let body_tokens = self.collect_brace_block()?;
                        let body = self.parse_stmt_list(body_tokens);
                        let mut on_abort = None;
                        if self.at_ident("on_abort") {
                            self.bump();
                            // `on_abort(err)` 的参数
                            if matches!(self.peek().kind, TokenKind::LParen) {
                                self.bump();
                                let mut depth = 1;
                                while depth > 0 {
                                    match self.peek().kind {
                                        TokenKind::LParen => { depth += 1; self.bump(); }
                                        TokenKind::RParen => { depth -= 1; self.bump(); }
                                        TokenKind::Eof => break,
                                        _ => { self.bump(); }
                                    }
                                }
                            }
                            if let Some(b) = self.parse_block() {
                                on_abort = Some(b);
                            }
                        }
                        Some(Stmt::Transaction {
                            body,
                            on_abort,
                            line,
                        })
                    }
                    _ => self.parse_expr_stmt(line),
                }
            }
            _ => self.parse_expr_stmt(line),
        }
    }

    /// 解析表达式语句（含 `or` 处理）。
    fn parse_expr_stmt(&mut self, line: usize) -> Option<Stmt> {
        let mut expr = self.parse_expr()?;
        // `expr or raise E` / `expr or { ... }`
        if self.at_ident("or") {
            self.bump();
            let handler = if self.at_ident("raise") {
                self.bump();
                let error = self.parse_expr()?;
                OrHandler::Raise {
                    error: Box::new(error),
                }
            } else {
                let b = self.parse_block()?;
                OrHandler::Block(b)
            };
            expr = Expr::Or {
                expr: Box::new(expr),
                handler,
            };
        }
        if matches!(self.peek().kind, TokenKind::Semi) {
            self.bump();
        }
        Some(Stmt::Expr { expr, line })
    }
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现语句解析器"
```

---

### Task 4: rule 解析接入 —— impl 体 → Vec<Stmt>

**Files:**
- Modify: `crates/hengc/src/parser.rs`
- Modify: `crates/hengc/src/ast.rs`

**Interfaces:**
- Consumes: Task 3 的 `parse_stmt_list`。
- Produces:
  - `RuleDecl.impl_body: Vec<Stmt>`（新增字段）
  - 现有 `RuleDecl.transitions` / `db_writes` / `outbox_calls` / `transactions` 字段**保持不变**（Task 5 再迁移）

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 的测试模块追加：

```rust
    #[test]
    fn rule_impl_body_is_parsed_into_statements() {
        let src = r#"
        rule A() {
          impl @ai {
            let sku = sku_before.unwrap();
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
            } on_abort(err) { return Err(err); }
            return Ok(ReservationStatus.Reserved);
          }
        }
        "#;
        let ast = parse(src);
        let body = &ast.rules[0].impl_body;
        assert_eq!(body.len(), 3, "得到 {:?}", body);
        assert!(matches!(&body[0], Stmt::Let { name, .. } if name == "sku"));
        assert!(matches!(&body[1], Stmt::Transaction { .. }));
        assert!(matches!(&body[2], Stmt::Return { .. }));
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，编译错误 `no field impl_body`。

- [ ] **Step 3: 实现**

`ast.rs`：`RuleDecl` 新增 `pub impl_body: Vec<Stmt>,`，并在 `parser.rs` 的 rule 构造处初始化为 `Vec::new()`。

`parser.rs` 的 `"impl"` 分支改为：

```rust
                        "impl" => {
                            sub.bump();
                            // 可选的 `@ai` 标记。
                            if matches!(sub.peek().kind, TokenKind::At) {
                                sub.bump();
                                if matches!(sub.peek().kind, TokenKind::Ident(_)) {
                                    sub.bump();
                                }
                            }
                            if let Some(b) = sub.collect_brace_block() {
                                rule.impl_body = sub.parse_stmt_list(b);
                                // 兼容旧的 token 扫描结果（本任务不删除，Task 5 迁移）。
                                let mut tmp = RuleDecl {
                                    name: rule.name.clone(),
                                    line: rule.line,
                                    params: Vec::new(),
                                    return_type: None,
                                    intent: None,
                                    idempotency: None,
                                    context_bindings: Vec::new(),
                                    contract: None,
                                    effects: Vec::new(),
                                    transitions: Vec::new(),
                                    db_writes: Vec::new(),
                                    outbox_calls: Vec::new(),
                                    transactions: Vec::new(),
                                    impl_body: Vec::new(),
                                };
                                scan_impl_block(&b, &mut tmp);
                                rule.transitions = tmp.transitions;
                                rule.db_writes = tmp.db_writes;
                                rule.outbox_calls = tmp.outbox_calls;
                                rule.transactions = tmp.transactions;
                            }
                        }
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS（既有 108 个测试全绿 + 新增 1 个）。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: rule 的 impl 体解析为语句序列"
```

---

### Task 5: 静态检查改用 AST

**Files:**
- Modify: `crates/hengc/src/checks/effects.rs`
- Modify: `crates/hengc/src/checks/transaction.rs`
- Modify: `crates/hengc/src/checks/state.rs`
- Modify: `crates/hengc/src/checks/contract.rs`
- Modify: `crates/hengc/src/ast.rs`（删除被 AST 取代的四个字段）
- Modify: `crates/hengc/src/parser.rs`（删除 `scan_impl_block` 及其辅助函数）

**Interfaces:**
- Consumes: Task 1-4 的 `Expr` / `Stmt`。
- Produces:
  - `crates/hengc/src/checks/extract.rs`（新增）：从 `impl_body` 抽取信息的公共函数
    - `pub fn collect_db_calls(body: &[Stmt]) -> Vec<DbWriteCall>`
    - `pub fn collect_outbox_calls(body: &[Stmt]) -> Vec<OutboxEnqueueCall>`
    - `pub fn collect_transition_calls(body: &[Stmt]) -> Vec<TransitionCall>`
    - `pub fn collect_transactions(body: &[Stmt]) -> Vec<TransactionBlock>`
    - `pub fn method_of(expr: &Expr) -> Option<(String, String)>`——若表达式形如 `db.<Entity>.<method>(...)`，返回 `(entity, method)`
  - `RuleDecl` 中 `transitions` / `db_writes` / `outbox_calls` / `transactions` 四个字段**删除**，检查器改为调用 `extract` 的函数。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/checks/extract.rs` 创建文件，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn body(src: &str) -> Vec<Stmt> {
        let tokens = Lexer::new(src).tokenize();
        Parser::new(tokens).parse_stmt_list(tokens)
    }

    #[test]
    fn collects_db_write_call_with_named_args() {
        let stmts = body("db.Sku.set_available(id: sku_id, available_qty: next_qty);");
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].entity, "Sku");
        assert_eq!(calls[0].method, "set_available");
        assert!(calls[0]
            .args
            .iter()
            .any(|(n, v)| n == "available_qty" && v == "next_qty"));
        assert!(calls[0].is_write);
    }

    #[test]
    fn collects_db_read_call_as_non_write() {
        let stmts = body("db.Sku.get(sku_id);");
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert!(!calls[0].is_write);
    }

    #[test]
    fn collects_calls_inside_transaction_body() {
        let stmts = body(
            "transaction { db.Sku.set_x(id: id); } on_abort(e) { return Err(e); }",
        );
        let calls = collect_db_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "set_x");
    }

    #[test]
    fn collects_outbox_call() {
        let stmts = body("outbox.enqueue(event.StockReserved(order_id));");
        let calls = collect_outbox_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].event_name, "StockReserved");
    }

    #[test]
    fn collects_transition_call_with_guard() {
        let stmts = body("transition(res.status, ReservationStatus.Reserved, expected_version: res.version);");
        let calls = collect_transition_calls(&stmts);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].target_state, "ReservationStatus.Reserved");
        assert!(calls[0].has_concurrency_guard);
    }

    #[test]
    fn collects_transaction_block_flags() {
        let stmts = body(
            "transaction { db.Sku.set_x(id: id); return Err(E); } on_abort(e) { return Err(e); }",
        );
        let txs = collect_transactions(&stmts);
        assert_eq!(txs.len(), 1);
        assert!(txs[0].has_direct_return);
        assert!(txs[0].has_on_abort);
    }

    #[test]
    fn transaction_without_on_abort_is_flagged() {
        let stmts = body("transaction { db.Sku.set_x(id: id); }");
        let txs = collect_transactions(&stmts);
        assert_eq!(txs.len(), 1);
        assert!(!txs[0].has_on_abort);
        assert!(!txs[0].has_direct_return);
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc extract`
Expected: FAIL，编译错误 `cannot find module extract`。

- [ ] **Step 3: 实现 `checks/extract.rs`**

```rust
//! 从 `impl` 体的 AST 中抽取检查所需的信息。
//!
//! 这些信息此前由 token 扫描得到；改为 AST 后，扫描规则更精确
//! （例如 `or raise` 的错误表达式不会被误当成调用实参）。

use crate::ast::{Arg, DbWriteCall, Expr, OutboxEnqueueCall, Stmt, TransactionBlock, TransitionCall};

/// 若表达式形如 `db.<Entity>.<method>(...)`，返回 `(entity, method)`。
pub fn method_of(expr: &Expr) -> Option<(String, String)> {
    match expr {
        Expr::MethodCall { receiver, method, .. } => match &**receiver {
            Expr::Field { base, name } => match &**base {
                Expr::Ident(root) if root == "db" => Some((name.clone(), method.clone())),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// 收集 `db.<Entity>.<method>(...)` 调用。
pub fn collect_db_calls(body: &[Stmt]) -> Vec<DbWriteCall> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| {
        if let Stmt::Expr { expr, line } = stmt {
            collect_db_calls_in(expr, &mut out, *line);
        }
    });
    out
}

/// 收集 `outbox.enqueue(event.<Name>(...))` 调用。
pub fn collect_outbox_calls(body: &[Stmt]) -> Vec<OutboxEnqueueCall> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| {
        if let Stmt::Expr { expr, line } = stmt {
            if let Expr::Call { callee, args } = expr {
                if let Expr::Field { base, name } = &**callee {
                    if name == "enqueue" {
                        if let Expr::Ident(root) = &**base {
                            if root == "outbox" {
                                if let Some(Arg::Positional(first)) = args.first() {
                                    if let Some(event) = event_name(first) {
                                        out.push(OutboxEnqueueCall {
                                            event_name: event,
                                            line: *line,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    out
}

/// 收集 `transition(...)` 调用。
pub fn collect_transition_calls(body: &[Stmt]) -> Vec<TransitionCall> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| {
        if let Stmt::Expr { expr, line } = stmt {
            collect_transitions_in(expr, &mut out, *line);
        }
    });
    out
}

/// 收集 `transaction { ... } on_abort(..) { ... }` 块。
pub fn collect_transactions(body: &[Stmt]) -> Vec<TransactionBlock> {
    let mut out = Vec::new();
    walk_stmts(body, &mut |stmt| {
        if let Stmt::Transaction {
            body,
            on_abort,
            line,
        } = stmt
        {
            let has_direct_return = body.iter().any(|s| {
                matches!(s, Stmt::Return { .. })
            });
            out.push(TransactionBlock {
                has_direct_return,
                has_on_abort: on_abort.is_some(),
                line: *line,
            });
        }
    });
    out
}
```

**加上递归遍历辅助**：

```rust
/// 深度遍历语句序列（含嵌套块与表达式内的块）。
fn walk_stmts(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in stmts {
        f(s);
        walk_expr(&expr_of(s), f);
    }
}

/// 取语句中包含的表达式（若任何）。
fn expr_of(stmt: &Stmt) -> Option<Expr> {
    match stmt {
        Stmt::Expr { expr, .. } => Some(expr.clone()),
        Stmt::Let { init, .. } => Some(init.clone()),
        Stmt::Return { value: Some(v), .. } => Some(v.clone()),
        Stmt::Raise { error, .. } => Some(error.clone()),
        Stmt::Transaction { body, on_abort, .. } => {
            // 事务体与 on_abort 都要遍历。
            let mut acc = Vec::new();
            for s in body {
                if let Some(e) = expr_of(s) {
                    acc.push(Stmt::Expr { expr: e, line: 0 });
                }
            }
            if let Some(b) = on_abort {
                for s in &b.stmts {
                    if let Some(e) = expr_of(s) {
                        acc.push(Stmt::Expr { expr: e, line: 0 });
                    }
                }
            }
            if acc.is_empty() {
                None
            } else {
                Some(Expr::Block { stmts: acc })
            }
        }
    }
}
```

**更简单的做法**（推荐采用，避免克隆）：把遍历写成显式递归，直接访问 `Stmt` 与 `Expr`：

```rust
fn walk_stmts(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::Let { init, .. } => walk_expr(init, f),
            Stmt::Expr { expr, .. } => walk_expr(expr, f),
            Stmt::Return { value: Some(v), .. } => walk_expr(v, f),
            Stmt::Raise { error, .. } => walk_expr(error, f),
            Stmt::Transaction { body, on_abort, .. } => {
                walk_stmts(body, f);
                if let Some(b) = on_abort {
                    walk_stmts(&b.stmts, f);
                }
            }
        }
    }
}

fn walk_expr(expr: &Expr, f: &mut dyn FnMut(&Stmt)) {
    match expr {
        Expr::Field { base, .. } => walk_expr(base, f),
        Expr::Call { callee, args } => {
            walk_expr(callee, f);
            for a in args {
                walk_arg(a, f);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            walk_expr(receiver, f);
            for a in args {
                walk_arg(a, f);
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            walk_expr(lhs, f);
            walk_expr(rhs, f);
        }
        Expr::Unary { operand, .. } => walk_expr(operand, f),
        Expr::Match { scrutinee, arms } => {
            walk_expr(scrutinee, f);
            for a in arms {
                match &a.body {
                    MatchBody::Expr(e) => walk_expr(e, f),
                    MatchBody::Stmt(s) => walk_stmts(std::slice::from_ref(s), f),
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            walk_expr(cond, f);
            walk_expr(then_branch, f);
            if let Some(e) = else_branch {
                walk_expr(e, f);
            }
        }
        Expr::Block { stmts } => walk_stmts(stmts, f),
        Expr::Or { expr, handler } => {
            walk_expr(expr, f);
            match handler {
                OrHandler::Raise { error } => walk_expr(error, f),
                OrHandler::Block(b) => walk_stmts(&b.stmts, f),
            }
        }
        Expr::IntLiteral(_)
        | Expr::StringLiteral(_)
        | Expr::BoolLiteral(_)
        | Expr::Path { .. }
        | Expr::Ident(_) => {}
    }
}

fn walk_arg(arg: &Arg, f: &mut dyn FnMut(&Stmt)) {
    match arg {
        Arg::Positional(e) => walk_expr(e, f),
        Arg::Named { value, .. } => walk_expr(value, f),
    }
}
```

**注意**：`walk_expr` 遍历到 `Expr::Block` 时，其中的 `Stmt` 需要能被 `f` 看到——上面的实现里 `walk_stmts` 会调用 `f`，所以嵌套块内的语句也会被访问。✓

**db 调用的收集**（在 `walk_expr` 之外单独做，因为它需要匹配 `Expr::MethodCall`）：

```rust
fn collect_db_calls_in(expr: &Expr, out: &mut Vec<DbWriteCall>, line: usize) {
    match expr {
        Expr::MethodCall { receiver, method, args } => {
            if let Expr::Field { base, name } = &**receiver {
                if let Expr::Ident(root) = &**base {
                    if root == "db" {
                        out.push(DbWriteCall {
                            entity: name.clone(),
                            method: method.clone(),
                            args: args
                                .iter()
                                .filter_map(|a| match a {
                                    Arg::Named { name, value } => {
                                        Some((name.clone(), expr_text(value)))
                                    }
                                    Arg::Positional(_) => None,
                                })
                                .collect(),
                            is_write: is_write_method(method),
                            line,
                        });
                    }
                }
            }
        }
        Expr::Or { expr, .. } => collect_db_calls_in(expr, out, line),
        _ => {}
    }
}

/// 把表达式还原为紧凑文本（用于具名实参的值）。
fn expr_text(expr: &Expr) -> String {
    match expr {
        Expr::IntLiteral(n) => n.to_string(),
        Expr::StringLiteral(s) => format!("\"{}\"", s),
        Expr::BoolLiteral(b) => b.to_string(),
        Expr::Ident(s) => s.clone(),
        Expr::Path { segments } => segments.join("."),
        Expr::Field { base, name } => format!("{}.{}", expr_text(base), name),
        Expr::Call { callee, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => expr_text(e),
                    Arg::Named { name, value } => format!("{}: {}", name, expr_text(value)),
                })
                .collect();
            format!("{}({})", expr_text(callee), a.join(", "))
        }
        Expr::MethodCall {
            receiver,
            method,
            args,
        } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| match x {
                    Arg::Positional(e) => expr_text(e),
                    Arg::Named { name, value } => format!("{}: {}", name, expr_text(value)),
                })
                .collect();
            format!("{}.{}({})", expr_text(receiver), method, a.join(", "))
        }
        Expr::Binary { op, lhs, rhs } => {
            format!("{} {} {}", expr_text(lhs), binop_text(*op), expr_text(rhs))
        }
        Expr::Unary { op, operand } => {
            format!("{}{}", unop_text(*op), expr_text(operand))
        }
        Expr::Match { .. } => "match { .. }".to_string(),
        Expr::If { .. } => "if { .. }".to_string(),
        Expr::Block { .. } => "{ .. }".to_string(),
        Expr::Or { expr, .. } => format!("{} or ..", expr_text(expr)),
    }
}

/// 方法名是否属于写操作。
fn is_write_method(method: &str) -> bool {
    method.starts_with("set_")
        || method.starts_with("insert")
        || method.starts_with("update")
        || method.starts_with("delete")
        || method.ends_with("_all")
        || method.ends_with("_many")
        || method == "upsert"
        || method == "get_or_init"
        || method == "increment"
        || method == "decrement"
}

/// 取出 `event.<Name>` 的名字。
fn event_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Call { callee, .. } => match &**callee {
            Expr::Field { base, name } => match &**base {
                Expr::Ident(root) if root == "event" => Some(name.clone()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}
```

**transition 调用的收集**：

```rust
fn collect_transitions_in(expr: &Expr, out: &mut Vec<TransitionCall>, line: usize) {
    match expr {
        Expr::Call { callee, args } => {
            if let Expr::Ident(name) = &**callee {
                if name == "transition" {
                    let mut target_state = String::new();
                    let mut has_guard = false;
                    for (i, a) in args.iter().enumerate() {
                        match a {
                            Arg::Positional(e) => {
                                if i == 1 {
                                    target_state = path_text(e);
                                }
                            }
                            Arg::Named { name, .. } => {
                                if name == "expected_version" || name == "when" {
                                    has_guard = true;
                                }
                            }
                        }
                    }
                    if !target_state.is_empty() {
                        out.push(TransitionCall {
                            target_state,
                            has_concurrency_guard: has_guard,
                            line,
                        });
                    }
                }
            }
        }
        Expr::Or { expr, .. } => collect_transitions_in(expr, out, line),
        _ => {}
    }
}

/// 路径表达式的文本（`ReservationStatus.Reserved`）。
fn path_text(expr: &Expr) -> String {
    match expr {
        Expr::Path { segments } => segments.join("."),
        Expr::Field { base, name } => format!("{}.{}", path_text(base), name),
        _ => expr_text(expr),
    }
}
```

- [ ] **Step 4: 迁移四个检查器**

`checks/effects.rs`：
```rust
for rule in &ast.rules {
    let db_calls = extract::collect_db_calls(&rule.impl_body);
    for wr in &db_calls { ... }
    for ob in &extract::collect_outbox_calls(&rule.impl_body) { ... }
}
```

`checks/transaction.rs`：
```rust
for rule in &ast.rules {
    for tx in &extract::collect_transactions(&rule.impl_body) { ... }
}
```

`checks/state.rs`：
```rust
for rule in &ast.rules {
    for tr in &extract::collect_transition_calls(&rule.impl_body) { ... }
}
```

`checks/contract.rs`：E402 的方法名来源改为 `extract::method_of`（对 context 绑定的表达式），其余不变。

**同时删除** `ast.rs` 中 `RuleDecl` 的 `transitions` / `db_writes` / `outbox_calls` / `transactions` 四个字段，以及 `parser.rs` 中的 `scan_impl_block` 与相关辅助函数（`parse_db_call` / `parse_outbox_call` / `parse_transition_call` / `is_write_method` / `contains_direct_return` / `skip_nested_transaction` / `skip_brace_block` / `skip_paren_block`）——**注意 `skip_brace_block` / `skip_paren_block` 也被 `contains_direct_return` 使用，一并删除**。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。**若既有测试失败，说明 AST 抽取与原 token 扫描行为不一致——逐条对齐，不得修改既有测试的期望值。**

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "refactor: 静态检查改用 AST 抽取实现细节"
```

---

### Task 6: 端到端 —— 规范示例的完整 AST

**Files:**
- Create: `crates/hengc/tests/ast_shape.rs`

**Interfaces:**
- Consumes: 全部前置任务。
- Produces: 对 `examples/valid_reserve_stock.heng` 的 AST 形状断言测试。

- [ ] **Step 1: 写测试**

创建 `crates/hengc/tests/ast_shape.rs`：

```rust
use std::path::Path;

use hengc::ast::{Expr, Stmt};
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn parse_file(name: &str) -> hengc::ast::ProgramAst {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    let src = std::fs::read_to_string(&p).unwrap();
    Parser::new(Lexer::new(&src).tokenize()).parse_program()
}

#[test]
fn reserve_stock_impl_has_expected_statement_shape() {
    let ast = parse_file("valid_reserve_stock.heng");
    assert_eq!(ast.rules.len(), 1);
    let body = &ast.rules[0].impl_body;
    // let sku = match (...) { ... };
    // let next_qty: StockQty = ... or { ... };
    // transaction { ... } on_abort(err) { ... }
    // return Ok(...);
    assert_eq!(body.len(), 4, "得到 {:#?}", body);
    match &body[0] {
        Stmt::Let { name, init, .. } => {
            assert_eq!(name, "sku");
            assert!(matches!(init, Expr::Match { .. }));
        }
        other => panic!("期望 Let, 得到 {:?}", other),
    }
    match &body[1] {
        Stmt::Let { name, ty, init, .. } => {
            assert_eq!(name, "next_qty");
            assert_eq!(ty.as_deref(), Some("StockQty"));
            assert!(matches!(init, Expr::Or { .. }));
        }
        other => panic!("期望 Let, 得到 {:?}", other),
    }
    assert!(matches!(&body[2], Stmt::Transaction { .. }));
    assert!(matches!(&body[3], Stmt::Return { .. }));
}

#[test]
fn reserve_stock_contract_is_fully_parsed() {
    let ast = parse_file("valid_reserve_stock.heng");
    let c = ast.rules[0].contract.as_ref().unwrap();
    assert_eq!(c.requires.len(), 1);
    assert_eq!(c.requires[0].text, "qty >= 1");
    assert!(c.requires[0].comparison.is_some());
    assert_eq!(c.checks.len(), 1);
    assert_eq!(c.ensures.len(), 2);
    assert_eq!(c.after_refs.len(), 1);
}
```

- [ ] **Step 2: 运行测试**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test ast_shape`
Expected: PASS。若失败，按实际 AST 结构调整**测试**（AST 形状描述的是实现选择），但**不得**削弱断言强度。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: 添加规范示例的 AST 形状断言"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| M2-2 | Rust codegen + `heng-runtime`（SQLite：事务、乐观锁、Outbox）+ `hengc build` → **编译出可执行文件** |
| M2-3 | PostgreSQL 后端 |
| M3 | Spec-to-Test 生成器 + 契约覆盖率 + 失败上下文回喂 AI |
| M4 | 增量校验 + 双视图 + LSP |

## Self-Review

- **规范覆盖**：规范 §3.1 `ReserveStock` 示例的全部构造 → 本计划「覆盖的语言子集」表逐条对应；§3.4 契约语义 → 检查器迁移到 AST 后行为不变（既有测试锁定）。
- **Review Focus 覆盖**：#1 `or raise` 不混入实参 → Task 2 的 `parse_call_args` 不解析 `or`（它在 `parse_expr_stmt` 层处理）+ Task 5 的 `collect_db_calls_in` 只看 `Expr::MethodCall`；#2 match 内 return → Task 1 定义 `MatchBody { Expr | Stmt }`，Task 2 的 `parse_match_expr` 先按**语句**解析分支体，是表达式就解包成 `Expr`、否则保留为 `Stmt`——因此 `None => return Err(...)` 的 `return` 正确归属 rule；#3 具名实参顺序无关 → Task 2 的 `parse_call_args` 按出现顺序处理，不假设位置；#4 transaction 内 return vs on_abort 内 return → Task 5 的 `collect_transactions` 只看 `body` 不看 `on_abort`；#5 解析失败不吞掉 rule → Task 4 的 rule 始终保留。
- **步骤粒度**：每个步骤一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`Expr`/`Stmt`/`Arg`/`Pattern`/`BinOp` 在 Task 1 定义，Task 2-5 消费；`extract` 的函数签名在 Task 5 Step 3 固定并被 Task 5 Step 4 的四个检查器使用。
- **比例**：6 个任务对应 6 个可独立验收的交付物。
