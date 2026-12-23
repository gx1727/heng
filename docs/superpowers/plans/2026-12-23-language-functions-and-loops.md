# A 阶段第一刀：`function` + 循环 + 局部可变绑定 实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 给 Heng 加上纯计算单元 `function`（可被 rule 调用、编译期强制无副作用）与语句层的循环 / 赋值，让真实业务逻辑写得出来。

**Architecture:** 编译器侧三块：① `function` 作为与 `rule` 并列的顶层声明（**复用** `parse_rule_decl` 的主体逻辑，只换关键字与落点类型）② 语句层新增 `while` / `for` / `break` / `continue` / `x = e` 与表达式 `a..b`（词法补 `..` token，修数字字面量吞 `.` 的问题）③ 新检查模块 `checks/function.rs` 产出 `E701`–`E704`。codegen 增 `generate_functions`，并给 `CodegenCtx` 加 `function_names` 以便把 `ApplyDiscount(...)` 映射成 `apply_discount(...)`。

**Tech Stack:** Rust 1.98 / edition 2021；`hengc` crate 依赖仍只有 serde + serde_json；生成项目仅 std。

**Spec:** `docs/superpowers/specs/2026-12-23-language-functions-and-loops-design.md`（已批准）

---

## Global Constraints

- 生成项目**零外部依赖**；`hengc` 不新增依赖。
- 诊断码唯一真源是 `crates/hengc/src/diagnostic.rs` 的 `codes`；新增 4 个码后 `ALL_CODES` 从 26 → **30**，同步改 `diagnostic.rs` 里 `assert_eq!(ALL_CODES.len(), 26)` 与 `docs/design/spec-v0.1.md` 的诊断表（`tests/spec_sync.rs` 锁定两者相等）。
- 既有诊断码语义**不得改动**；既有 CLI 行为不得回退。
- `device`：`let` 生成的 Rust 绑定一律改为 `let mut`（生成项目已有 `#![allow(unused_mut)]`）。
- function 纯度是硬条件：`impl` 内不得出现 `db.*` / `outbox.enqueue` / `transaction`（E701）、不得调用 rule（E702）、不得声明 `effects` / `context` / `idempotency` 块或 `contract.checks`（E703）。
- 每个任务结束必须：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 三项全绿，然后提交（中文提交信息，`feat:` / `test:` / `docs:` 前缀）。
- **与设计文档的一处收敛**：`contract { checks { ... } }` 也算 E703（设计文档只写了 effects/context/idempotency 三个块；function 没有状态快照，`checks` 无意义）——记为执行台账里的裁定。

---

## Review Focus

1. **`0..n` 的词法边界**：`read_number` 会吞掉单个 `.`，于是 `0..3` 被切成 `0.` + `.` + `3`——必须改成「只在 `.` 后面紧跟数字时才吞」，并加 `..` token。→ Task 2 词法测试 + Task 6 e2e 的区间循环。
2. **`x == y;` 不能被当成赋值**：`==` 是独立 token `EqEq`，赋值只认单个 `Equals`。→ Task 2 解析测试。
3. **循环体里的 db 调用必须仍被发现**：`checks/extract.rs::walk_stmts` 若不递归进 `While` / `For` 体，rule 里循环内的未声明写操作会漏报 E201。→ Task 3 测试。
4. **跨文件的 function → rule 调用**：E702 需要看到全部 rule，必须走合并 HIR 通道，不能只看单文件 AST。→ Task 3 测试（两个临时文件）。
5. **function 的纯调用映射**：`ApplyDiscount(...)` 必须生成 `apply_discount(...)`（`snake`），漏映射会生成编译不过的 Rust。→ Task 5 构建测试。

---

## 文件结构总览

| 文件 | 责任 |
|---|---|
| `crates/hengc/src/ast.rs`（改） | `FunctionDecl`、`ProgramAst.functions` |
| `crates/hengc/src/lexer.rs`（改） | `TokenKind::DotDot`、修 `read_number` 吞点 |
| `crates/hengc/src/expr.rs`（改） | `Expr::Range`、`Stmt::While/For/Break/Continue/Assign` |
| `crates/hengc/src/parser.rs`（改） | `parse_function_decl`（复用 `parse_rule_like`）、`while`/`for`/`break`/`continue`/赋值、`..` 区间 |
| `crates/hengc/src/hir.rs`（改） | `HirFunction`、`HirProgram.functions` |
| `crates/hengc/src/checks/function.rs`（新） | E701 / E702 / E703 / E704 |
| `crates/hengc/src/checks/extract.rs`（改） | `walk_stmts` 递归新语句、`walk_expr` 处理 `Range` |
| `crates/hengc/src/checks/mod.rs`（改） | 接入新检查；`merged_hir_of_files` |
| `crates/hengc/src/diagnostic.rs`（改） | 4 个新码常量 + `ALL_CODES` 30 |
| `crates/hengc/src/codegen.rs`（改） | 新语句生成、`let mut`、`generate_functions`、调用名映射 |
| `crates/hengc/src/main.rs`（改） | `check` 接入、`build` 闸门与 `app.rs` 拼装 |
| `docs/design/spec-v0.1.md`（改） | 诊断表 4 行 |
| `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`（改） | 语言速查 / 能力 / 路线图 / 变更日志 |
| `crates/hengc/tests/function_parse.rs`、`loop_parse.rs`、`function_check.rs`、`function_build.rs`、`function_e2e.rs`（新） | 各任务测试 |

---

### Task 1: `function` 声明前端（AST → parser → HIR）

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`
- Modify: `crates/hengc/src/hir.rs`
- Test: `crates/hengc/tests/function_parse.rs`

**Interfaces:**
- Consumes: 无
- Produces:
  ```rust
  // ast.rs
  pub struct ProgramAst { /* 既有字段 */ pub functions: Vec<FunctionDecl> }
  #[derive(Debug, Clone)]
  pub struct FunctionDecl {
      pub name: String,
      pub line: usize,
      pub params: Vec<Param>,
      pub return_type: Option<String>,
      pub intent: Option<String>,
      pub contract: Option<ContractDecl>,
      pub impl_body: Vec<crate::expr::Stmt>,
      /// 是否（非法地）声明了 effects / context / idempotency 块（E703 用）。
      pub has_effects: bool,
      pub has_context: bool,
      pub has_idempotency: bool,
  }
  // hir.rs
  pub struct HirProgram { /* 既有字段 */ pub functions: Vec<HirFunction> }
  #[derive(Debug, Clone)]
  pub struct HirFunction {
      pub name: String,
      pub params: Vec<HirParam>,
      pub return_type: Option<String>,
      pub intent: Option<String>,
      pub contract: HirContract,
      pub body: Vec<crate::expr::Stmt>,
      pub has_effects: bool,
      pub has_context: bool,
      pub has_idempotency: bool,
  }
  ```
- parser 内部重构：把 `parse_rule_decl` 中「关键字之后」的全部逻辑抽成私有 `fn parse_rule_like(&mut self) -> Option<RuleDecl>`；`parse_rule_decl` = `bump()` + `parse_rule_like()`；新增 `pub fn parse_function_decl(&mut self) -> Option<FunctionDecl>` = `bump()`（`function`）+ `parse_rule_like()` 后映射成 `FunctionDecl`（`has_*` 由 `RuleDecl` 对应集合是否非空推出）。`parse_program` 的 `match name` 加 `"function"` 分支。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/function_parse.rs`：

```rust
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn parses_function_with_contract_and_impl() {
    let h = hir(r#"
        type Qty = Int(min: 1);
        function ApplyDiscount(qty: Qty, price: Int): Result<Int, DiscountError> {
          intent { "按数量打折。" }
          contract { requires(qty >= 1); }
          impl { let total = price * qty; return Ok(total); }
        }
    "#);
    assert_eq!(h.functions.len(), 1);
    let f = &h.functions[0];
    assert_eq!(f.name, "ApplyDiscount");
    assert_eq!(f.params.len(), 2);
    assert_eq!(f.params[0].ty, "Qty");
    assert_eq!(f.return_type.as_deref(), Some("Result<Int, DiscountError>"));
    assert_eq!(f.intent.as_deref(), Some("按数量打折。"));
    assert_eq!(f.contract.requires.len(), 1);
    assert!(!f.body.is_empty());
}

#[test]
fn flags_effect_blocks_in_function() {
    let h = hir(r#"
        function F() {
          context { x_before: Option<S> = db.S.get(id); }
          effects { read(db.S, by: id); }
          idempotency { key: (id); }
          impl { return Ok(1); }
        }
    "#);
    let f = &h.functions[0];
    assert!(f.has_context);
    assert!(f.has_effects);
    assert!(f.has_idempotency);
}

#[test]
fn rule_and_function_coexist() {
    let h = hir(r#"
        function A(): Int { impl { return 1; } }
        rule R(): Result<Int, E> { impl { return Ok(A()); } }
    "#);
    assert_eq!(h.functions.len(), 1);
    assert_eq!(h.rules.len(), 1);
    assert_eq!(h.rules[0].name, "R");
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test function_parse`
Expected: FAIL —— 编译错误（`HirProgram` 无 `functions` 字段）。

- [ ] **Step 3: 实现 AST / parser / HIR**

按上面的 Interfaces 加 `FunctionDecl`、`HirFunction`、`parse_function_decl`、`parse_rule_like`；`build_hir` 里遍历 `ast.functions` 构造 `HirFunction`（`contract` 三件套与 rule 同样映射：`requires` / `checks` / `ensures`）。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test function_parse`
Expected: PASS，3 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/ast.rs crates/hengc/src/parser.rs crates/hengc/src/hir.rs crates/hengc/tests/function_parse.rs
git commit -m "feat: 新增 function 声明的前端解析与 HIR 节点"
```

---

### Task 2: 循环与赋值前端（lexer `..` / expr / parser）

**Files:**
- Modify: `crates/hengc/src/lexer.rs`
- Modify: `crates/hengc/src/expr.rs`
- Modify: `crates/hengc/src/parser.rs`
- Test: `crates/hengc/tests/loop_parse.rs`

**Interfaces:**
- Consumes: 无
- Produces:
  ```rust
  // lexer.rs
  TokenKind::DotDot,   // ".."，`match_two_char` 里加 `".." => Some(TokenKind::DotDot)`
  // read_number：只在前瞻字符是 ascii 数字时才吞掉 `.`
  // expr.rs
  Expr::Range { start: Box<Expr>, end: Box<Expr> }
  Stmt::While { cond: Expr, body: Vec<Stmt>, line: usize }
  Stmt::For { var: String, iter: Expr, body: Vec<Stmt>, line: usize }
  Stmt::Break { line: usize }
  Stmt::Continue { line: usize }
  Stmt::Assign { name: String, value: Expr, line: usize }
  ```
- parser 规则（写死，避免歧义）：
  - `while (cond) { body }`：`cond` 用 `parse_expr`（括号可有可无；实现为：bump `while` → 若 `LParen` 则 `bump` 后再 `parse_expr`，随后吃掉 `RParen` → 否则直接 `parse_expr`）→ `collect_brace_block` → `parse_stmt_list`。
  - `for <var> in <iter> { body }`：bump `for` → `expect_ident` → 期望 `Ident("in")` → `parse_expr` 作 `iter` → brace block。
  - `break;` / `continue;`：bump 关键字，可选吃掉 `;`。
  - 赋值：`parse_stmt` 的 `TokenKind::Ident(kw)` 分支里，**若 `kw` 不是已知语句关键字**且 `peek_at(1)` 是 `TokenKind::Equals`（单 `=`，`==` 是 `EqEq`）→ 解析 `Stmt::Assign { name: kw, value: parse_expr, line }`，可选吃掉 `;`。
  - 区间：`parse_expr_prec` 在**二元运算符循环之后、`or` 之前**：`if min_prec <= 1 && matches!(peek, DotDot) { bump; end = parse_expr_prec(2)?; lhs = Range{start: lhs, end} }`。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/loop_parse.rs`：

```rust
use hengc::expr::{Expr, Stmt};
use hengc::lexer::{Lexer, TokenKind};
use hengc::parser::Parser;

fn stmts(src: &str) -> Vec<Stmt> {
    let tokens = Lexer::new(src).tokenize();
    let mut p = Parser::new(tokens);
    p.parse_stmt_list(tokens)
}

#[test]
fn range_does_not_get_swallowed_by_number_literal() {
    let toks = Lexer::new("0..3").tokenize();
    let kinds: Vec<&TokenKind> = toks.iter().map(|t| &t.kind).collect();
    assert!(matches!(kinds[0], TokenKind::NumberLit(s) if s == "0"), "{:?}", kinds);
    assert!(matches!(kinds[1], TokenKind::DotDot), "{:?}", kinds);
    assert!(matches!(kinds[2], TokenKind::NumberLit(s) if s == "3"), "{:?}", kinds);
}

#[test]
fn float_literal_still_works() {
    let toks = Lexer::new("1.5").tokenize();
    assert!(matches!(&toks[0].kind, TokenKind::NumberLit(s) if s == "1.5"));
}

#[test]
fn parses_while_with_cond_and_body() {
    let s = stmts("while (i < n) { i = i + 1; }");
    match &s[0] {
        Stmt::While { cond, body, .. } => {
            assert!(matches!(cond, Expr::Binary { .. }));
            assert_eq!(body.len(), 1);
        }
        other => panic!("期望 While，得到 {:?}", other),
    }
}

#[test]
fn parses_for_range() {
    let s = stmts("for i in 0..3 { acc = acc + i; }");
    match &s[0] {
        Stmt::For { var, iter, body, .. } => {
            assert_eq!(var, "i");
            assert!(matches!(iter, Expr::Range { .. }));
            assert_eq!(body.len(), 1);
        }
        other => panic!("期望 For，得到 {:?}", other),
    }
}

#[test]
fn parses_break_continue_assign() {
    let s = stmts("while (x) { break; continue; x = 1; }");
    match &s[0] {
        Stmt::While { body, .. } => {
            assert!(matches!(body[0], Stmt::Break { .. }));
            assert!(matches!(body[1], Stmt::Continue { .. }));
            assert!(matches!(&body[2], Stmt::Assign { name, .. } if name == "x"));
        }
        other => panic!("期望 While，得到 {:?}", other),
    }
}

#[test]
fn equality_is_not_assignment() {
    let s = stmts("x == y;");
    assert!(matches!(&s[0], Stmt::Expr { .. }), "{:?}", s[0]);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test loop_parse`
Expected: FAIL —— 编译错误（无 `DotDot` / `Stmt::While` 等）。

- [ ] **Step 3: 实现 lexer / expr / parser**

按上面的 Interfaces 与规则实现。注意 `read_number` 的前瞻判断：读取 `rest` 时若 `c == '.'` 且 `!seen_dot`，仅当 `rest[idx + 1..]` 的首字符是 ascii 数字时才吞掉该 `.`（`seen_dot = true; end = ...`），否则 `break`。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test loop_parse`
Expected: PASS，6 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/lexer.rs crates/hengc/src/expr.rs crates/hengc/src/parser.rs crates/hengc/tests/loop_parse.rs
git commit -m "feat: 新增 while/for/break/continue/赋值语句与区间表达式的前端"
```

> 注：Step 2 会先遇到「`read_number` 吞掉 `.`」导致的失败——这正是 TDD 要抓的。

---

### Task 3: 静态检查 E701–E704

**Files:**
- Create: `crates/hengc/src/checks/function.rs`
- Modify: `crates/hengc/src/checks/extract.rs`（`walk_stmts` 递归新语句、`walk_expr` 处理 `Range`）
- Modify: `crates/hengc/src/checks/mod.rs`
- Modify: `crates/hengc/src/diagnostic.rs`
- Modify: `crates/hengc/src/checks/service.rs`（复用 `merged_hir_of_files`）
- Modify: `crates/hengc/src/main.rs`（`run_check` 调 `check_function_files`）
- Modify: `docs/design/spec-v0.1.md`（诊断表 4 行）
- Test: `crates/hengc/tests/function_check.rs`

**Interfaces:**
- Consumes: Task 1 的 `HirFunction`、Task 2 的新 `Stmt` 变体
- Produces:
  ```rust
  // checks/mod.rs
  pub fn merged_hir_of_files(files: &[std::path::PathBuf]) -> crate::hir::HirProgram;
  // checks/function.rs
  pub fn check_function_purity(ast: &ProgramAst, diags: &mut Vec<Diagnostic>); // E701、E703（单文件 AST 足够）
  pub fn check_loops(ast: &ProgramAst, diags: &mut Vec<Diagnostic>);          // E704（规则与 function 的体内都查）
  pub fn check_function_program(hir: &HirProgram) -> Vec<Diagnostic>;         // E702（需要全部 rule 名）
  pub fn check_function_files(files: &[std::path::PathBuf]) -> Vec<Diagnostic>; // 读文件 → merged HIR → E702
  ```
  诊断码（`diagnostic.rs` 的 `codes` 模块，常量名与此一致）：
  - `E701_IMPURE_FUNCTION`（ERROR）：function 的 `impl` 里出现 `db.*` 调用、`outbox.enqueue` 或 `transaction` 块。`rule` 字段填 function 名。
  - `E702_FUNCTION_CALLS_RULE`（ERROR）：function 体内调用了某条 rule（callee 是 `Expr::Ident` 且等于某条 rule 名，含循环体内）。`rule` 字段填 function 名。
  - `E703_FUNCTION_HAS_EFFECTS`（ERROR）：function 声明了 `effects` / `context` / `idempotency` 块或 `contract.checks` 非空。
  - `E704_LOOP_CONTROL_OUTSIDE_LOOP`（ERROR）：`break` / `continue` 出现在任何循环体之外（含 rule 体内）。`rule` 字段填所属 rule / function 名。
  `ALL_CODES` 追加 4 个 → 长度 30（同步改 `diagnostic.rs` 的长度断言）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/function_check.rs`：

```rust
use hengc::checks::function::{
    check_function_files, check_function_program, check_function_purity, check_loops,
};
use hengc::checks::check_ast;
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn ast(src: &str) -> hengc::ast::ProgramAst {
    Parser::new(Lexer::new(src).tokenize()).parse_program()
}

fn purity_codes(src: &str) -> Vec<String> {
    let mut d = Vec::new();
    check_function_purity(&ast(src), &mut d);
    d.into_iter().map(|x| x.code.to_string()).collect()
}

fn program_codes(src: &str) -> Vec<String> {
    let h = build_hir(&ast(src));
    check_function_program(&h).into_iter().map(|d| d.code.to_string()).collect()
}

#[test]
fn db_call_in_function_is_e701() {
    let c = purity_codes(
        "function F(): Int { impl { let x = db.Sku.get(1); return 1; } }",
    );
    assert!(c.contains(&"E701_IMPURE_FUNCTION".to_string()), "{:?}", c);
}

#[test]
fn transaction_in_function_is_e701() {
    let c = purity_codes(
        "function F(): Int { impl { transaction { let x = 1; } on_abort(e) { return Err(e); } return 1; } }",
    );
    assert!(c.contains(&"E701_IMPURE_FUNCTION".to_string()), "{:?}", c);
}

#[test]
fn outbox_in_function_is_e701() {
    let c = purity_codes(
        "function F(): Int { impl { outbox.enqueue(event.X(1)) or raise E.Bad; return 1; } }",
    );
    assert!(c.contains(&"E701_IMPURE_FUNCTION".to_string()), "{:?}", c);
}

#[test]
fn function_block_violations_are_e703() {
    let c = purity_codes(
        "function F(): Int { effects { read(db.S, by: id); } impl { return 1; } }",
    );
    assert!(c.contains(&"E703_FUNCTION_HAS_EFFECTS".to_string()), "{:?}", c);
    let c = purity_codes(
        "function F(): Int { context { s_before: Option<S> = db.S.get(id); } impl { return 1; } }",
    );
    assert!(c.contains(&"E703_FUNCTION_HAS_EFFECTS".to_string()), "{:?}", c);
}

#[test]
fn function_calling_rule_is_e702() {
    let c = program_codes(
        "rule R(): Result<Int, E> { impl { return Ok(1); } } function F(): Int { impl { return R(); } }",
    );
    assert!(c.contains(&"E702_FUNCTION_CALLS_RULE".to_string()), "{:?}", c);
}

#[test]
fn break_outside_loop_is_e704() {
    let mut d = Vec::new();
    check_loops(&ast("rule R(): Result<Int, E> { impl { break; return Ok(1); } }"), &mut d);
    assert!(d.iter().any(|x| x.code == "E704_LOOP_CONTROL_OUTSIDE_LOOP"), "{:?}", d);
}

#[test]
fn break_inside_loop_is_fine() {
    let mut d = Vec::new();
    check_loops(
        &ast("function F(): Int { impl { while (x) { break; } return 1; } }"),
        &mut d,
    );
    assert!(d.is_empty(), "{:?}", d);
}

#[test]
fn rule_loop_body_db_call_still_reported() {
    // Review Focus #3：循环体内的 db 写必须仍被 E201 抓到。
    let diags = check_ast(&ast(
        r#"rule R(): Result<Int, E> {
             impl { while (x) { db.Sku.set_available(id: 1, available_qty: 2); } return Ok(1); }
           }"#,
    ));
    assert!(
        diags.iter().any(|d| d.code == "E201_UNDECLARED_EFFECT"),
        "{:?}",
        diags
    );
}

#[test]
fn cross_file_function_calling_rule_is_e702() {
    let dir = std::env::temp_dir().join("hengc-function-check");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.heng");
    let b = dir.join("b.heng");
    std::fs::write(&a, "rule R(): Result<Int, E> { impl { return Ok(1); } }").unwrap();
    std::fs::write(&b, "function F(): Int { impl { return R(); } }").unwrap();
    let c: Vec<String> = check_function_files(&[a, b])
        .into_iter()
        .map(|d| d.code.to_string())
        .collect();
    assert!(c.contains(&"E702_FUNCTION_CALLS_RULE".to_string()), "{:?}", c);
}

#[test]
fn clean_function_called_by_rule_has_no_diagnostics() {
    let src = r#"
        type Qty = Int(min: 1);
        function Doubled(qty: Qty): Qty { impl { return qty * 2; } }
        rule R(qty: Qty): Result<Int, E> { impl { let x = Doubled(qty); return Ok(x); } }
    "#;
    assert!(purity_codes(src).is_empty());
    assert!(program_codes(src).is_empty());
    let mut d = Vec::new();
    check_loops(&ast(src), &mut d);
    assert!(d.is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test function_check`
Expected: FAIL —— `checks::function` 模块不存在。

- [ ] **Step 3: 实现检查模块**

要点：
- `check_function_purity`：遍历 `ast.functions`：
  - `has_effects || has_context || has_idempotency || contract.checks 非空` → E703（每个 function 一条，行号取 function 行）；
  - `extract::collect_db_calls(&f.impl_body)` 非空、`collect_outbox_calls` 非空、或体内出现 `Stmt::Transaction` → E701。
- `check_loops`：对 `ast.rules` 与 `ast.functions` 的 body 做带 `in_loop: bool` 的递归遍历：进入 `Stmt::While` / `Stmt::For` 的 body 时置 `true`，遇到 `Stmt::Break` / `Stmt::Continue` 且 `!in_loop` → E704。
- `check_function_program(hir)`：对每个 `hir.functions` 的 body 收集所有 `Expr::Call` 的 `Ident` callee（递归进循环/嵌套块/匹配分支）；若 callee 命中 `hir.rules` 的名字 → E702。
- `check_function_files(files)`：用 `checks::merged_hir_of_files` 读文件合并 HIR 后调 `check_function_program`。
- `checks/mod.rs`：`pub mod function;`；在 `check_files_with_stats` 的「未命中」分支与 `check_texts` 里对每个 AST 调 `check_function_purity` + `check_loops`；`main.rs` 的 `run_check` 在 service 检查之后追加 `hengc::checks::function::check_function_files(&files)` 并 `sort_diagnostics`。
- `checks/extract.rs`：`walk_stmts` 增加对 `While` / `For` / `Assign` 的递归（`While`/`For` 递归 body，`Assign` walk value）；`walk_expr` 增加 `Expr::Range` 递归 start/end。
- `checks/service.rs` 的 `check_service_files` 改用 `merged_hir_of_files`（消除重复解析逻辑）。
- `docs/design/spec-v0.1.md` 诊断表追加 4 行（级别 ERROR，文案参照设计文档 §4.3）。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test function_check`
Expected: PASS，10 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/checks crates/hengc/src/diagnostic.rs crates/hengc/src/main.rs crates/hengc/tests/function_check.rs docs/design/spec-v0.1.md
git commit -m "feat: 新增 function 纯度与循环控制检查（E701–E704）"
```

---

### Task 4: codegen —— 新语句与 `let mut`

**Files:**
- Modify: `crates/hengc/src/codegen.rs`
- Test: `crates/hengc/src/codegen.rs` 内 `#[cfg(test)]`

**Interfaces:**
- Consumes: Task 2 的 `Stmt::While/For/Break/Continue/Assign`、`Expr::Range`
- Produces: `gen_stmt` / `gen_expr` 对新变体的生成：
  - `Stmt::While` → `while <cond> { ... }`
  - `Stmt::For` → `for <var> in <iter> { ... }`
  - `Stmt::Break` → `break;`；`Stmt::Continue` → `continue;`
  - `Stmt::Assign` → `<name> = <value>;`
  - `Expr::Range` → `(<start>..<end>)`
  - `Stmt::Let` → **`let mut <name>[: <ty>] = <init>;`**

- [ ] **Step 1: 写失败测试**（加到 `codegen.rs` 的 `mod tests`）：

```rust
    fn ctx_of(hir: &crate::hir::HirProgram) -> CodegenCtx<'_> {
        CodegenCtx {
            hir,
            rule_name: "R".to_string(),
            param_types: std::collections::HashMap::new(),
            error_type: String::new(),
            option_bindings: std::collections::HashSet::new(),
        }
    }

    #[test]
    fn gen_stmt_renders_let_as_mut() {
        // 既有 gen_stmt_renders_let_with_type 的期望值同步改成 `let mut next_qty: StockQty = 0;`
    }

    #[test]
    fn gen_stmt_renders_while_and_assign() {
        // while (i < n) { i = i + 1; }
        // 期望包含 `while i < n {` 与 `i = i + 1;`
    }

    #[test]
    fn gen_stmt_renders_for_range() {
        // for i in 0..3 { acc = acc + i; }
        // 期望包含 `for i in 0..3 {`
    }

    #[test]
    fn gen_stmt_renders_break_and_continue() {
        // 期望 `break;` 与 `continue;`
    }
```

（用既有 `build_hir` + `CodegenCtx` 构造方式写 `ctx`；测试名与期望字符串如上，实现者按既有测试风格补全代码。）

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --lib codegen`
Expected: FAIL —— 新变体未生成 / `let` 仍是不可变。

- [ ] **Step 3: 实现生成**

按上面的生成形态改 `gen_stmt` / `gen_expr`；`gen_stmt` 的 `Stmt::Let` 两个分支都加 `mut`。`Expr::Range` 在 `gen_expr` 里生成 `format!("({}..{})", gen_expr(start), gen_expr(end))`。

- [ ] **Step 4: 跑测试确认通过 + 全量回归**

Run: `cargo test -p hengc --lib codegen` → PASS。
Run: `cargo test --workspace` → 若有既有测试断言 `let ` 不带 `mut`（如 `build_behavior.rs` / `spectest.rs` 的生成期望），把它们同步改成 `let mut`（这是行为变更的预期后果，不是 bug）。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/codegen.rs crates/hengc/tests
git commit -m "feat: 生成 while/for/break/continue/赋值与区间；let 绑定改为 mut"
```

---

### Task 5: codegen `function` + 调用名映射 + build 闸门

**Files:**
- Modify: `crates/hengc/src/codegen.rs`
- Modify: `crates/hengc/src/main.rs`
- Test: `crates/hengc/tests/function_build.rs`

**Interfaces:**
- Consumes: Task 1 的 `HirFunction`、Task 3 的 `checks::function::*`、Task 4 的生成器
- Produces:
  ```rust
  // codegen.rs
  pub fn generate_functions(hir: &HirProgram) -> String;
  pub struct CodegenCtx<'a> { /* 既有字段 */ pub function_names: std::collections::HashSet<String> }
  ```
  - `generate_functions`：对每个 `HirFunction` 生成
    ```rust
    pub fn <snake(name)>(<param>: <rust_ty>, ...) -> <ret> {
        // requires 断言：crate::runtime::assert_or_panic(<expr>, "function <Name> requires violated: <文本>", &"function=<Name> phase=requires")
        <impl 体>
        // 尾表达式绑定成 `let __result = <tail>;`（与 rule 同构）
        // ensures 断言：只在 __result.is_ok() 时（返回 Result 时）/ 无条件（否则）
        //   ctx 文案 "function=<Name> phase=ensures"
        __result
    }
    ```
    实现上复用 `generate_rule` 里的表达式生成（`gen_block` / `gen_expr`），但不生成 ctx、快照、事务。`requires` 的比较式用既有 `comparison_to_expr`；`ensures` 复用既有 `rewrite_ensures`（无 `_before` 引用时直接返回表达式文本）。
  - `gen_expr` 的 `Expr::Call` 分支：callee 是 `Expr::Ident(name)` 且 `ctx.function_names.contains(name)` → 生成 `snake(name)(args...)`。
  - `CodegenCtx` 新增字段后，**所有构造点**（`generate_rule`、`generate_function`、`codegen.rs` 内测试，含 Task 4 新增的 `ctx_of` 辅助函数）都要补 `function_names`。
  - `main.rs`：`run_build` 把 `hengc::codegen::generate_functions(&hir)` 拼进 `app.rs`；生成前跑闸门：对每个 AST 跑 `check_function_purity` + `check_loops`，再跑 `check_function_program(&hir)`，有 error 就按既有格式打印诊断并 `ExitCode::from(1)`（与 service 检查同一段逻辑，必要时抽成小函数）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/function_build.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn build_generates_function_and_call_mapping() {
    let dir = std::env::temp_dir().join("hengc-function-build");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"fnsvc\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/a.heng"),
        r#"
        type Qty = Int(min: 1);
        enum E { Bad; }
        function Doubled(qty: Qty): Qty {
          contract { requires(qty >= 1); }
          impl { return qty * 2; }
        }
        function SumTo(n: Int): Int {
          impl {
            let mut i = 0;
            let mut acc = 0;
            while (i < n) { acc = acc + i; i = i + 1; }
            return acc;
          }
        }
        rule R(qty: Qty): Result<Int, E> {
          impl { let d = Doubled(qty); let s = SumTo(3); return Ok(d + s); }
        }
    "#,
    )
    .unwrap();
    let out = hengc()
        .args([
            "build",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
            "--out",
            dir.join("out").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let app = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(app.contains("pub fn doubled("), "{}", app);
    assert!(app.contains("pub fn sum_to("), "{}", app);
    assert!(app.contains("let d = doubled(qty)"), "{}", app);
    assert!(app.contains("let mut acc"), "{}", app);
    assert!(app.contains("while i < n {"), "{}", app);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test function_build`
Expected: FAIL —— `pub fn doubled` 不存在（function 未被生成）。

- [ ] **Step 3: 实现 `generate_functions` + `function_names` + main 接入 + build 闸门**

按上面的 Interfaces 实现。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test function_build`
Expected: PASS。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/codegen.rs crates/hengc/src/main.rs crates/hengc/tests/function_build.rs
git commit -m "feat: 生成 function 与调用名映射，build 增加纯度闸门"
```

---

### Task 6: 端到端 + 文档

**Files:**
- Create: `crates/hengc/tests/function_e2e.rs`
- Modify: `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`

**Interfaces:**
- Consumes: Task 5 的 build 产物
- Produces: 可运行的 `function` + 循环端到端验证，与三份文档同步

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/function_e2e.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn built_program_runs_function_with_loops() {
    let dir = std::env::temp_dir().join("hengc-function-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"fnrun\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/a.heng"),
        r#"
        enum E { Bad; }
        function SumWhile(n: Int): Int {
          impl {
            let mut i = 0;
            let mut acc = 0;
            while (i < n) { acc = acc + i; i = i + 1; }
            return acc;
          }
        }
        function SumFor(n: Int): Int {
          impl {
            let mut acc = 0;
            for i in 0..n { acc = acc + i; }
            return acc;
          }
        }
        function Clamped(acc: Int): Int {
          impl {
            let mut x = acc;
            for i in 0..100 {
              if (x > 10) { break; }
              if (i == 0) { continue; }
              x = x + 1;
            }
            return x;
          }
        }
        rule Total(n: Int): Result<Int, E> {
          impl {
            let a = SumWhile(n);
            let b = SumFor(n);
            return Ok(a + b);
          }
        }
    "#,
    )
    .unwrap();
    let out = hengc()
        .args([
            "build",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
            "--out",
            dir.join("out").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(dir.join("out/target/debug/fnrun")).output().unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    // SumWhile(3) = 0+1+2 = 3；SumFor(3) = 3；rule Total 打印 `rule Total => Ok(6)`
    assert!(stdout.contains("rule Total => Ok(6)"), "{}", stdout);
}
```

> 注：测试源码里的 `continue` 已在循环体内（越过 E704）。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test function_e2e`
Expected: FAIL（先按上面注记修正测试源码确保合法，再确认是「未实现导致失败」而非诊断拦截）。

- [ ] **Step 3: 跑测试确认通过（若 Step 2 的失败来自测试源码而非实现，先修测试源码再确认）**

Run: `cargo test -p hengc --test function_e2e` → PASS。

- [ ] **Step 4: 更新文档**

- `docs/guide.md`：
  - 「语言速查」加 `function` 与 `while` / `for` / 赋值的小节示例；
  - 「诊断码表」加 E701–E704 四行；
  - 「当前语言限制」更新：去掉「没有 while/for 循环」「没有闭包」（闭包仍在限制里），保留 import / 泛型 / `for` 只接受区间与 `List<T>` 值。
- `README.md`：「当前能力」补 function 与循环/赋值；「状态与路线图」加 `M6 语言能力` 行（已完成）。
- `README.en.md`：同步。
- `CHANGELOG.md`：顶部加 `## [Unreleased]` 小节，Added 里列 `function`、`while`/`for`/`break`/`continue`、赋值与区间、E701–E704。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/tests/function_e2e.rs docs/guide.md README.md README.en.md CHANGELOG.md
git commit -m "feat: function 与循环端到端测试；文档同步 A 阶段能力"
```

---

## 收尾

- [ ] `cargo test --workspace` 全绿、`bash demo/run.sh` 跑通。
- [ ] 在 `docs/superpowers/specs/2026-12-23-language-functions-and-loops-design.md` 末尾追加「实施结果」小节（交付了什么、与设计的偏差，含「`contract.checks` 也算 E703」这条裁定）。
- [ ] 提交 `docs: 记录 A 阶段第一刀实施结果`。
