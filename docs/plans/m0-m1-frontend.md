# Heng 前端静态护栏（M0+M1）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `../../prototype/rust-checker-prototype.md` 落成真实的 `hengc` cargo crate，实现 Heng 的完整前端静态护栏（13 条诊断码全部可触发），并交付 `hengc check` 命令（文本 + JSON 输出）作为 AI 的快速反馈通道。

**Architecture:** 单 crate `hengc`（lib + bin），分四层：`lexer` → `parser`（产出 AST）→ `checks/`（六个静态检查模块，共享 `ProgramAst`）→ `cli`（`check` 子命令，文本/JSON 输出）。契约表达式在 v0.1 **按文本模式分析**（不建表达式 AST），`*_after` 快照由 impl 中的写调用参数合成。所有检查只依赖 AST，不连数据库、不调 cargo。

**Tech Stack:** Rust 1.98（edition 2021）、cargo workspace、`serde` + `serde_json`（仅用于 JSON 诊断输出）、内置 `#[test]` 测试框架。M0/M1 不引入任何其他第三方依赖。

**Spec:** `../design/overview.md`（决策与边界）、`../design/spec-v0.1.md`（语法）、`../../prototype/rust-checker-prototype.md`（原型来源）

---

## Global Constraints

- Rust 工具链固定 **1.98.1**；所有 crate 使用 `edition = "2021"`，`rust-version = "1.98"`。
- 依赖白名单（超出即视为违规）：`serde`（derive）、`serde_json`。M0/M1 **不得**引入 `anyhow`、`clap`、`proptest`、`blake3`、`sqlx` 或任何其他 crate。
- 代码风格：`cargo fmt --check` 与 `cargo clippy -- -D warnings` 必须通过；禁止 `unwrap()`/`expect()` 出现在非 test 代码中（用 `match`/`?` 或返回 `Option`/`Result`）。
- 诊断码常量集中在 `crates/hengc/src/diagnostic.rs` 的 `codes` 模块，**唯一真源**；禁止在别处硬编码诊断码字符串。
- 诊断排序：输出前按 `(line, code)` 升序稳定排序，同 `(line, code)` 按产生顺序保持。
- 诊断消息**中文正文 + 英文诊断码**；JSON 字段名为英文（`code`/`severity`/`rule`/`line`/`message`）。
- 严重级别仅两种：`Error`（阻断编译）与 `Warn`（不阻断）。
- 所有新增诊断必须同时有「触发用例」与「不触发的干净用例」两个测试。
- 提交信息用 Conventional Commits（`feat:`/`fix:`/`test:`/`docs:`/`refactor:`/`chore:`）。
- 工作区根目录为 `/home/bgxs/work/heng`；本计划所有路径相对于该目录。

---

## Review Focus

以下是规范暗示、但任何任务都容易遗漏、且最可能咬到真实使用者的问题。每个都在所属任务里配了测试。

1. **畸形输入不得 panic**：源文件含未闭合 `{`、字符串里含 `->`、文件以 UTF-8 中文注释结尾时，词法/语法分析必须返回「语法错误诊断」或空结果，**绝不允许 panic 或死循环**。
2. **行号必须指向用户真正写错的那一行**：`db.Sku.set_available(...)` 越界写，报的行号是那一行，不是 rule 声明行。
3. **空项目零诊断**：空文件、只有注释的文件、只有 `type`/`state` 声明的文件，检查器必须返回**零诊断**（不能误报 E4xx）。
4. **JSON 输出必须稳定**：同一输入两次运行输出逐字节一致（字段顺序固定、诊断已排序），否则 AI 无法可靠 diff。
5. **规则名重复**：两个同名 rule 不得互相污染诊断归属（每条诊断的 `rule` 字段必须是它所属的那个 rule 名）。

---

## File Structure

```
heng/
├── Cargo.toml                      # workspace 根（Task 1 创建）
├── .gitignore                      # Task 1
├── crates/
│   └── hengc/
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs              # 公开 API：check_source / check_ast
│           ├── diagnostic.rs       # Severity / Diagnostic / codes 模块（唯一真源）
│           ├── lexer.rs            # TokenKind / Token / Lexer
│           ├── ast.rs              # ProgramAst 及全部 AST 节点
│           ├── parser.rs           # Parser：声明解析 + rule 块解析 + impl 扫描
│           ├── types.rs            # TypeTable / 类型检查（E501/E502/E503）
│           └── checks/
│               ├── mod.rs          # check_ast 调度 + 诊断排序
│               ├── state.rs        # E101 / W102
│               ├── effects.rs      # E201 / E202
│               ├── transaction.rs  # E301
│               ├── contract.rs     # E401 / E402 / E405 / W103
│               └── idempotency.rs  # E403
│       └── tests/
│           ├── cli.rs              # CLI 端到端（Task 10）
│           ├── examples.rs        # examples/ 目录端到端（Task 11）
│           └── spec_sync.rs        # 规范文档诊断码表一致性（Task 12）
└── examples/
    ├── valid_reserve_stock.heng
    ├── e101_invalid_transition.heng
    ├── e201_undeclared_effect.heng
    ├── e301_unsafe_transaction_exit.heng
    ├── e405_after_snapshot_missing.heng
    └── malformed.heng
```

---

### Task 1: 工作区、诊断模型与 CLI 骨架

**Files:**
- Create: `Cargo.toml`（workspace 根）
- Create: `.gitignore`
- Create: `crates/hengc/Cargo.toml`
- Create: `crates/hengc/src/lib.rs`
- Create: `crates/hengc/src/diagnostic.rs`
- Create: `crates/hengc/src/main.rs`
- Test: `crates/hengc/src/diagnostic.rs`（内联 `#[cfg(test)] mod tests`）

**Interfaces:**
- Consumes: 无
- Produces:
  - `hengc::diagnostic::Severity { Error, Warn }`，方法 `Severity::as_str(&self) -> &'static str`（返回 `"error"` / `"warn"`）。
  - `hengc::diagnostic::Diagnostic { pub code: &'static str, pub severity: Severity, pub rule: String, pub line: usize, pub message: String }`，字段全部 pub。
  - `hengc::diagnostic::codes` 模块常量：`E101_INVALID_TRANSITION`、`W102_MISSING_CONCURRENCY_GUARD`、`W103_MISSING_ENSURES`、`E201_UNDECLARED_EFFECT`、`E202_EFFECT_SCOPE_EXCEEDED`、`E301_UNSAFE_TRANSACTION_EXIT`、`E401_CONTRACT_UNVERIFIABLE`、`E402_CONTEXT_SIDE_EFFECT`、`E403_IDEMPOTENCY_ORDER`、`E405_AFTER_SNAPSHOT_MISSING`、`E501_TYPE_MISMATCH`、`E502_REFINEMENT_VIOLATION`、`E503_UNDECLARED_NAME`（类型 `&'static str`）。
  - `Diagnostic::new(code: &'static str, severity: Severity, rule: impl Into<String>, line: usize, message: impl Into<String>) -> Diagnostic`。
  - `Diagnostic::error(...)` / `Diagnostic::warn(...)` 两个便捷构造函数。
  - `pub const ALL_CODES: [&str; 13]`，供 Task 12 的文档一致性测试使用。

- [ ] **Step 1: 初始化 git 仓库并写 `.gitignore`**

```bash
cd /home/bgxs/work/heng
git init
cat > .gitignore <<'EOF'
/target
**/*.rs.bk
Cargo.lock.orig
EOF
```

`.gitignore` 内容必须是上面三行（`/target`、`**/*.rs.bk`、`Cargo.lock.orig`），不写别的。

- [ ] **Step 2: 创建 workspace 根 `Cargo.toml`**

内容：

```toml
[workspace]
members = ["crates/hengc"]
resolver = "2"
```

- [ ] **Step 3: 创建 `crates/hengc/Cargo.toml`**

内容：

```toml
[package]
name = "hengc"
version = "0.1.0"
edition = "2021"
rust-version = "1.98"
description = "Heng 语言前端与静态检查器"

[dependencies]
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"

[lib]
name = "hengc"
path = "src/lib.rs"

[[bin]]
name = "hengc"
path = "src/main.rs"
```

- [ ] **Step 4: 写失败的测试（诊断模型）**

在 `crates/hengc/src/diagnostic.rs` 顶部先放测试模块，测试内容：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_as_str_is_stable() {
        assert_eq!(Severity::Error.as_str(), "error");
        assert_eq!(Severity::Warn.as_str(), "warn");
    }

    #[test]
    fn diagnostic_error_constructor_sets_fields() {
        let d = Diagnostic::error(codes::E101_INVALID_TRANSITION, "ReserveStock", 42, "目标状态非法");
        assert_eq!(d.code, "E101_INVALID_TRANSITION");
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.rule, "ReserveStock");
        assert_eq!(d.line, 42);
        assert_eq!(d.message, "目标状态非法");
    }

    #[test]
    fn all_codes_has_no_duplicates_and_expected_length() {
        let mut seen = std::collections::HashSet::new();
        for c in ALL_CODES.iter() {
            assert!(seen.insert(*c), "重复诊断码: {}", c);
        }
        assert_eq!(ALL_CODES.len(), 13);
    }
}
```

- [ ] **Step 5: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: FAIL，编译错误提示 `cannot find type Severity` / `cannot find value codes`（文件尚不存在或内容为空）。

- [ ] **Step 6: 实现 `diagnostic.rs`**

文件内容（完整）：

```rust
//! 诊断模型与诊断码唯一真源。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warn,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub rule: String,
    pub line: usize,
    pub message: String,
}

impl Diagnostic {
    pub fn new(
        code: &'static str,
        severity: Severity,
        rule: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Diagnostic {
            code,
            severity,
            rule: rule.into(),
            line,
            message: message.into(),
        }
    }

    pub fn error(
        code: &'static str,
        rule: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Self::new(code, Severity::Error, rule, line, message)
    }

    pub fn warn(
        code: &'static str,
        rule: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Self::new(code, Severity::Warn, rule, line, message)
    }
}

/// 全部诊断码的唯一真源。禁止在其他文件硬编码诊断码字符串。
pub mod codes {
    pub const E101_INVALID_TRANSITION: &str = "E101_INVALID_TRANSITION";
    pub const W102_MISSING_CONCURRENCY_GUARD: &str = "W102_MISSING_CONCURRENCY_GUARD";
    pub const W103_MISSING_ENSURES: &str = "W103_MISSING_ENSURES";
    pub const E201_UNDECLARED_EFFECT: &str = "E201_UNDECLARED_EFFECT";
    pub const E202_EFFECT_SCOPE_EXCEEDED: &str = "E202_EFFECT_SCOPE_EXCEEDED";
    pub const E301_UNSAFE_TRANSACTION_EXIT: &str = "E301_UNSAFE_TRANSACTION_EXIT";
    pub const E401_CONTRACT_UNVERIFIABLE: &str = "E401_CONTRACT_UNVERIFIABLE";
    pub const E402_CONTEXT_SIDE_EFFECT: &str = "E402_CONTEXT_SIDE_EFFECT";
    pub const E403_IDEMPOTENCY_ORDER: &str = "E403_IDEMPOTENCY_ORDER";
    pub const E405_AFTER_SNAPSHOT_MISSING: &str = "E405_AFTER_SNAPSHOT_MISSING";
    pub const E501_TYPE_MISMATCH: &str = "E501_TYPE_MISMATCH";
    pub const E502_REFINEMENT_VIOLATION: &str = "E502_REFINEMENT_VIOLATION";
    pub const E503_UNDECLARED_NAME: &str = "E503_UNDECLARED_NAME";
}

pub const ALL_CODES: [&str; 13] = [
    codes::E101_INVALID_TRANSITION,
    codes::W102_MISSING_CONCURRENCY_GUARD,
    codes::W103_MISSING_ENSURES,
    codes::E201_UNDECLARED_EFFECT,
    codes::E202_EFFECT_SCOPE_EXCEEDED,
    codes::E301_UNSAFE_TRANSACTION_EXIT,
    codes::E401_CONTRACT_UNVERIFIABLE,
    codes::E402_CONTEXT_SIDE_EFFECT,
    codes::E403_IDEMPOTENCY_ORDER,
    codes::E405_AFTER_SNAPSHOT_MISSING,
    codes::E501_TYPE_MISMATCH,
    codes::E502_REFINEMENT_VIOLATION,
    codes::E503_UNDECLARED_NAME,
];
```

- [ ] **Step 7: 创建 `lib.rs` 与 `main.rs` 骨架**

`crates/hengc/src/lib.rs`（本任务只声明已存在的 `diagnostic` 模块，其余模块在各自任务中追加）：

```rust
//! Heng 语言前端：词法、语法、静态检查。

pub mod diagnostic;
```

`crates/hengc/src/main.rs`：

```rust
fn main() {
    // CLI 在 Task 10 实现；M0 阶段先保证二进制可运行。
    std::process::exit(0);
}
```

- [ ] **Step 8: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS，3 个测试全绿。

- [ ] **Step 9: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "chore: 初始化 heng workspace 与诊断模型"
```

---

### Task 2: 词法分析器

**Files:**
- Create: `crates/hengc/src/lexer.rs`
- Modify: `crates/hengc/src/lib.rs`（加入 `pub mod lexer;`）

**Interfaces:**
- Consumes: 无
- Produces:
  - `hengc::lexer::TokenKind` 枚举，变体：`Ident(String)`、`StringLit(String)`、`NumberLit(String)`、`Arrow`、`LParen`、`RParen`、`LBrace`、`RBrace`、`LBrack`、`RBrack`、`Semi`、`Comma`、`Dot`、`Colon`、`Equals`、`Ge`、`Le`、`EqEq`、`Ne`、`AndAnd`、`OrOr`、`Bang`、`Plus`、`Minus`、`Star`、`Slash`、`Percent`、`Eof`。
  - `hengc::lexer::Token { pub kind: TokenKind, pub line: usize }`。
  - `hengc::lexer::Lexer<'a>::new(src: &'a str) -> Lexer<'a>`。
  - `Lexer::tokenize(&mut self) -> Vec<Token>`——永不 panic、永不返回空（至少含一个 `Eof`）。
  - `hengc::lexer::TokenKind::describe(&self) -> &'static str`，用于语法错误消息（返回变体对应的英文标识，如 `"ident"`、`"string"`、`"{"`）。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/lexer.rs` 建文件，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        Lexer::new(src).tokenize().into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn lexes_identifiers_and_numbers() {
        assert_eq!(
            kinds("qty 42"),
            vec![TokenKind::Ident("qty".into()), TokenKind::NumberLit("42".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn lexes_string_literal_with_escapes() {
        assert_eq!(
            kinds(r#""a\"b""#),
            vec![TokenKind::StringLit("a\"b".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn lexes_two_char_operators_before_single_char() {
        assert_eq!(
            kinds(">= <= == != && ||"),
            vec![
                TokenKind::Ge, TokenKind::Le, TokenKind::EqEq, TokenKind::Ne,
                TokenKind::AndAnd, TokenKind::OrOr, TokenKind::Eof
            ]
        );
    }

    #[test]
    fn arrow_inside_string_is_not_arrow_token() {
        assert_eq!(
            kinds(r#""a -> b""#),
            vec![TokenKind::StringLit("a -> b".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn skips_line_and_block_comments() {
        assert_eq!(
            kinds("// 注释\n/* 块 */ x"),
            vec![TokenKind::Ident("x".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn tracks_line_numbers() {
        let toks = Lexer::new("a\nb\nc").tokenize();
        assert_eq!(toks[0].line, 1);
        assert_eq!(toks[1].line, 2);
        assert_eq!(toks[2].line, 3);
    }

    #[test]
    fn unterminated_string_does_not_panic() {
        let toks = Lexer::new("\"abc").tokenize();
        assert!(matches!(toks[0].kind, TokenKind::StringLit(_)));
    }

    #[test]
    fn unknown_character_becomes_ident_and_does_not_panic() {
        let _ = Lexer::new("#$%^").tokenize();
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc lexer`
Expected: FAIL，编译错误 `cannot find module lexer`（`lib.rs` 尚未声明）或 `cannot find type TokenKind`。

- [ ] **Step 3: 实现 `lexer.rs`**

以 `../../prototype/rust-checker-prototype.md` 第 1–200 行的 `TokenKind`/`Token`/`Lexer` 为基础，逐字移植以下行为：

- 空白跳过；`//` 到行尾为行注释；`/* ... */` 为块注释（未闭合块注释不 panic，视为到文件末尾结束）。
- 字符串：`"` 开头，读到未转义的 `"` 结束；支持 `\"`、`\\`、`\n`、`\t`；未闭合时读到 EOF 结束（不 panic）。
- 数字：连续数字（含单个 `.`）→ `NumberLit`。
- 标识符：`[A-Za-z_][A-Za-z0-9_]*` → `Ident`；允许中文标识符（每个非 ASCII 且非空白非标点的字符可作为标识符字符）。
- 双字符运算符优先：`->`、`>=`、`<=`、`==`、`!=`、`&&`、`||`。
- 单字符运算符：`( ) { } [ ] ; , . : = < > ! + - * / %`。
- 其他字符：跳过（不产生 token），保证不 panic、不死循环。
- 末尾追加 `TokenKind::Eof`，其 `line` 等于文件最后一行。

另外实现：

```rust
impl TokenKind {
    pub fn describe(&self) -> &'static str {
        match self {
            TokenKind::Ident(_) => "ident",
            TokenKind::StringLit(_) => "string",
            TokenKind::NumberLit(_) => "number",
            TokenKind::Arrow => "->",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBrace => "{",
            TokenKind::RBrace => "}",
            TokenKind::LBrack => "[",
            TokenKind::RBrack => "]",
            TokenKind::Semi => ";",
            TokenKind::Comma => ",",
            TokenKind::Dot => ".",
            TokenKind::Colon => ":",
            TokenKind::Equals => "=",
            TokenKind::Ge => ">=",
            TokenKind::Le => "<=",
            TokenKind::EqEq => "==",
            TokenKind::Ne => "!=",
            TokenKind::AndAnd => "&&",
            TokenKind::OrOr => "||",
            TokenKind::Bang => "!",
            TokenKind::Plus => "+",
            TokenKind::Minus => "-",
            TokenKind::Star => "*",
            TokenKind::Slash => "/",
            TokenKind::Percent => "%",
            TokenKind::Eof => "eof",
        }
    }
}
```

- [ ] **Step 4: 在 `lib.rs` 加入 `pub mod lexer;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc lexer`
Expected: PASS，8 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 Heng 词法分析器"
```

---

### Task 3: AST 定义与声明解析（type / schema / state）

**Files:**
- Create: `crates/hengc/src/ast.rs`
- Create: `crates/hengc/src/parser.rs`
- Modify: `crates/hengc/src/lib.rs`

**Interfaces:**
- Consumes: `hengc::lexer::{Token, TokenKind, Lexer}`。
- Produces（`hengc::ast`）:
  - `ProgramAst { pub types: Vec<TypeDecl>, pub schemas: Vec<SchemaDecl>, pub states: Vec<StateDecl>, pub rules: Vec<RuleDecl> }`，`Default` 可用。
  - `TypeDecl { pub name: String, pub kind: TypeKind, pub line: usize }`。
  - `TypeKind { Int { min: Option<i64>, max: Option<i64> }, Decimal { currency: String, scale: u32, min: Option<i64>, max: Option<i64> }, Id { entity: String }, Alias { target: String } }`。
  - `SchemaDecl { pub entity: String, pub fields: Vec<SchemaField>, pub line: usize }`。
  - `SchemaField { pub name: String, pub ty: String, pub line: usize }`。
  - `StateDecl { pub name: String, pub variants: Vec<String>, pub transitions: Vec<TransitionEdge>, pub line: usize }`。
  - `TransitionEdge { pub from: String, pub to: String, pub line: usize }`。
- Produces（`hengc::parser`）:
  - `Parser::new(tokens: Vec<Token>) -> Parser`。
  - `Parser::parse_program(&mut self) -> ProgramAst`——**绝不 panic**；遇到无法解析的顶层声明就跳过该声明继续。
  - `Parser::parse_type_decl(&mut self) -> Option<TypeDecl>`、`parse_schema_decl(&mut self) -> Option<SchemaDecl>`、`parse_state_decl(&mut self) -> Option<StateDecl>`（均为 `pub`，便于单测直接调用）。

**语法约定（v0.1，Task 3 只覆盖这三类声明）：**

```
type Quantity = Int(min: 1, max: 100);
type Amount   = Decimal(cur: CNY, scale: 2, min: 0);
type SkuId    = Id<Sku>;
type Alias    = Quantity;

schema {
  Sku {
    id: SkuId;
    available_qty: StockQty;
    version: Int;
  }
}

state ReservationStatus {
  Pending;
  Reserved;
  Released;

  transitions {
    Pending  -> Reserved;
    Reserved -> Released;
  }
}
```

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> ProgramAst {
        Parser::new(Lexer::new(src).tokenize()).parse_program()
    }

    #[test]
    fn parses_type_declarations() {
        let ast = parse("type Quantity = Int(min: 1, max: 100);");
        assert_eq!(ast.types.len(), 1);
        assert_eq!(ast.types[0].name, "Quantity");
        match &ast.types[0].kind {
            TypeKind::Int { min, max } => {
                assert_eq!(*min, Some(1));
                assert_eq!(*max, Some(100));
            }
            other => panic!("期望 Int, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_id_and_alias_and_decimal_types() {
        let ast = parse("type SkuId = Id<Sku>; type A = Quantity; type M = Decimal(cur: CNY, scale: 2, min: 0);");
        assert_eq!(ast.types.len(), 3);
        assert!(matches!(&ast.types[0].kind, TypeKind::Id { entity } if entity == "Sku"));
        assert!(matches!(&ast.types[1].kind, TypeKind::Alias { target } if target == "Quantity"));
        match &ast.types[2].kind {
            TypeKind::Decimal { currency, scale, min, .. } => {
                assert_eq!(currency, "CNY");
                assert_eq!(*scale, 2);
                assert_eq!(*min, Some(0));
            }
            other => panic!("期望 Decimal, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_schema_block() {
        let ast = parse("schema { Sku { id: SkuId; available_qty: StockQty; } }");
        assert_eq!(ast.schemas.len(), 1);
        assert_eq!(ast.schemas[0].entity, "Sku");
        assert_eq!(ast.schemas[0].fields.len(), 2);
        assert_eq!(ast.schemas[0].fields[1].name, "available_qty");
        assert_eq!(ast.schemas[0].fields[1].ty, "StockQty");
    }

    #[test]
    fn parses_state_with_variants_and_transitions() {
        let ast = parse("state S { Pending; Reserved; transitions { Pending -> Reserved; } }");
        assert_eq!(ast.states.len(), 1);
        assert_eq!(ast.states[0].variants, vec!["Pending".to_string(), "Reserved".to_string()]);
        assert_eq!(ast.states[0].transitions.len(), 1);
        assert_eq!(ast.states[0].transitions[0].from, "Pending");
        assert_eq!(ast.states[0].transitions[0].to, "Reserved");
    }

    #[test]
    fn unclosed_brace_does_not_panic() {
        let _ = parse("state S { Pending; transitions { Pending -> Reserved;");
    }

    #[test]
    fn unknown_top_level_construct_is_skipped() {
        let ast = parse("weird stuff ; type Q = Int(min: 0);");
        assert_eq!(ast.types.len(), 1);
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，编译错误 `cannot find module parser`。

- [ ] **Step 3: 实现 `ast.rs`**

内容（完整）：

```rust
//! Heng 抽象语法树。v0.1 的契约表达式以文本形式保存在 `ContractDecl` 中。

#[derive(Debug, Clone, Default)]
pub struct ProgramAst {
    pub types: Vec<TypeDecl>,
    pub schemas: Vec<SchemaDecl>,
    pub states: Vec<StateDecl>,
    pub rules: Vec<RuleDecl>,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    pub kind: TypeKind,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum TypeKind {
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

#[derive(Debug, Clone)]
pub struct SchemaDecl {
    pub entity: String,
    pub fields: Vec<SchemaField>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct SchemaField {
    pub name: String,
    pub ty: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct StateDecl {
    pub name: String,
    pub variants: Vec<String>,
    pub transitions: Vec<TransitionEdge>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TransitionEdge {
    pub from: String,
    pub to: String,
    pub line: usize,
}
```

`ast.rs` 中本任务还需要 `RuleDecl` 及其子结构（Task 4 填充具体字段，但类型必须先存在，否则 `ProgramAst` 编译不过）。先放占位定义，Task 4 精确化：

```rust
#[derive(Debug, Clone)]
pub struct RuleDecl {
    pub name: String,
    pub line: usize,
    pub params: Vec<Param>,
    pub return_type: Option<String>,
    pub intent: Option<String>,
    pub idempotency: Option<IdempotencyDecl>,
    pub context_bindings: Vec<ContextBinding>,
    pub contract: Option<ContractDecl>,
    pub effects: Vec<EffectDecl>,
    pub transitions: Vec<TransitionCall>,
    pub db_writes: Vec<DbWriteCall>,
    pub outbox_calls: Vec<OutboxEnqueueCall>,
    pub transactions: Vec<TransactionBlock>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Clone, Default)]
pub struct IdempotencyDecl {
    pub has_key: bool,
    pub key_fields: Vec<String>,
    pub has_replay_previous: bool,
    pub line: usize,
    pub appeared_after_context: bool,
}

#[derive(Debug, Clone)]
pub struct ContextBinding {
    pub name: String,
    pub expr_text: String,
    pub entity: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ContractDecl {
    pub requires: Vec<String>,
    pub checks: Vec<String>,
    pub ensures: Vec<String>,
    pub after_refs: Vec<AfterRef>,
    pub err_ensures_preserves_before: bool,
}

#[derive(Debug, Clone)]
pub struct AfterRef {
    pub base: String,
    pub field: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct EffectDecl {
    pub kind: String,
    pub target: String,
    pub max_rows: Option<u32>,
    pub versioned: bool,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TransitionCall {
    pub target_state: String,
    pub has_concurrency_guard: bool,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct DbWriteCall {
    pub entity: String,
    pub method: String,
    pub args: Vec<(String, String)>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct OutboxEnqueueCall {
    pub event_name: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TransactionBlock {
    pub has_direct_return: bool,
    pub has_on_abort: bool,
    pub line: usize,
}
```

- [ ] **Step 4: 实现 `parser.rs`（声明部分）**

以原型 `Parser` 的 token 游标模式为基础（字段 `tokens: Vec<Token>`、`idx: usize`，方法 `peek`/`bump`/`expect_ident`/`collect_balanced_brace_tokens`），实现：

- `parse_program`：循环 `peek()`，按首 token 分派：
  - `Ident("type")` → `parse_type_decl`
  - `Ident("schema")` → `parse_schema_decl`
  - `Ident("state")` → `parse_state_decl`
  - `Ident("rule")` → `parse_rule_decl`（Task 4 实现，本任务先跳过整个 rule 块）
  - 其他 → 跳到下一个 `;` 或块结束，继续循环。
  遇到 `Eof` 结束。
- `parse_type_decl`：`type` `Ident` `=` 基础类型 `(` 可选具名参数 `)` `;`
  - `Int(min: N, max: N)` / `Decimal(cur: X, scale: N, min: N, max: N)` / `Id<Entity>`（`Id` 后跟 `<` `Ident` `>`）/ 其他 `Ident` → `Alias`。
  - 参数顺序不限，未知参数忽略，`min`/`max` 解析为 `i64`。
- `parse_schema_decl`：`schema` `{` 重复：`Ident` `{` 重复 `Ident` `:` `Ident` `;` `}`。
- `parse_state_decl`：`state` `Ident` `{` 重复：`Ident` `;`（变体）或 `transitions` `{` 重复 `Ident` `->` `Ident` `;` `}`。
- 所有解析函数在遇到意外 token 时**返回 `None` 并把游标推进到安全的恢复点**（下一个 `;` 或配平的 `}`），保证不 panic、不死循环。

- [ ] **Step 5: 在 `lib.rs` 加入 `pub mod ast;` 与 `pub mod parser;`**

- [ ] **Step 6: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: PASS，6 个测试全绿。

- [ ] **Step 7: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 AST 定义与声明解析"
```

---

### Task 4: rule 解析（intent/idempotency/context/contract/effects/impl 扫描）

**Files:**
- Modify: `crates/hengc/src/parser.rs`
- Modify: `crates/hengc/src/ast.rs`（补 `RuleDecl` 精确字段，替换 Task 3 的占位）

**Interfaces:**
- Consumes: Task 2 的 `Token`/`TokenKind`、Task 3 的 AST 类型。
- Produces:
  - `Parser::parse_rule_decl(&mut self) -> Option<RuleDecl>`（`pub`）。
  - `RuleDecl` 字段与 Task 3 占位一致（此任务把 `ast.rs` 里的占位替换为最终版）。
  - `ContextBinding.entity: Option<String>`——从表达式文本中提取的 `db.<Entity>` 实体名（无则 `None`）。
  - `DbWriteCall.args: Vec<(String, String)>`——形如 `("available_qty", "next_qty")` 的具名参数列表。
  - `ContractDecl.after_refs: Vec<AfterRef>`——从 `ensures` 文本中提取的 `X_after` / `X_after.field` 引用。
  - `ContractDecl.err_ensures_preserves_before: bool`——存在 `result.is_err() implies ...` 且该表达式中出现 `X_before` 时为 `true`。

**rule 语法（v0.1）：**

```
rule ReserveStock(
  sku_id: SkuId,
  order_id: OrderId,
  qty: Quantity
): Result<ReservationStatus, ReserveError> {
  intent {
    "按订单与商品幂等锁定库存。"
  }

  idempotency {
    key: (order_id, sku_id);
    match_fields: [qty];
    on_mismatch: Err(ReserveError.IdempotencyConflict);
    replay: return_previous_result;
  }

  context {
    sku_before: Option<Sku> = db.Sku.get(sku_id);
    res_before: Option<StockReservation> = db.StockReservation.get(order_id, sku_id);
  }

  contract {
    requires(qty >= 1);
    checks {
      sku_before.is_some();
    }
    ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
  }

  effects {
    read(db.Sku, by: sku_id);
    write(db.Sku, by: sku_id, max_rows: 1, versioned);
    emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
  }

  impl @ai {
    let sku = match (sku_before) { Some(s) => s, None => return Err(ReserveError.SkuNotFound), };
    transaction {
      db.Sku.set_available(id: sku_id, available_qty: next_qty, expected_version: sku.version)
        or raise ReserveError.Conflict;
      outbox.enqueue(event.StockReserved(order_id, sku_id, qty)) or raise ReserveError.OutboxFailed;
    } on_abort(err) {
      return Err(err);
    }
    transition(res.status, ReservationStatus.Reserved, expected_version: res.version);
    return Ok(ReservationStatus.Reserved);
  }
}
```

**解析要点：**

- `impl` 块内的 `db.<Entity>.<method>(...)` 调用：`method` 与参数按 `,` 切分，每个参数 `name: value` 记入 `args`。
- `outbox.enqueue(event.<Name>(...))` 记为 `OutboxEnqueueCall { event_name }`。
- `transition(<expr>, <TargetState>, ...)` 记为 `TransitionCall`；参数中出现 `expected_version:` 或 `when:` 则 `has_concurrency_guard = true`。
- `transaction { ... } on_abort(...) { ... }`：块内出现 `return` 记 `has_direct_return = true`；出现 `on_abort` 记 `has_on_abort = true`。注意 `on_abort` 的函数体**不算**事务内的 `return`。
- `contract` 中 `requires(...)`、`checks { ... }`、`ensures(...)` 分别收集为文本列表；`ensures` 文本中用正则 `([A-Za-z_][A-Za-z0-9_]*)_after(?:\.([A-Za-z_][A-Za-z0-9_]*))?` 提取 `after_refs`。
- `context` 绑定行的表达式文本中，用正则 `db\.([A-Za-z_][A-Za-z0-9_]*)` 提取 `entity`。
- `effects` 中 `read/write/emit` 的 target 取 `db.X` / `event.X` 整体字符串；`max_rows: N` 记入 `max_rows`；出现 `versioned` 记 `versioned = true`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 的测试模块追加：

```rust
    #[test]
    fn parses_full_rule_with_all_blocks() {
        let src = r#"
        rule ReserveStock(
          sku_id: SkuId,
          order_id: OrderId,
          qty: Quantity
        ): Result<ReservationStatus, ReserveError> {
          intent { "锁定库存" }
          idempotency {
            key: (order_id, sku_id);
            match_fields: [qty];
            replay: return_previous_result;
          }
          context {
            sku_before: Option<Sku> = db.Sku.get(sku_id);
          }
          contract {
            requires(qty >= 1);
            checks { sku_before.is_some(); }
            ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
          }
          effects {
            read(db.Sku, by: sku_id);
            write(db.Sku, by: sku_id, max_rows: 1, versioned);
            emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
          }
          impl @ai {
            let sku = sku_before.unwrap();
            transaction {
              db.Sku.set_available(id: sku_id, available_qty: next_qty, expected_version: sku.version)
                or raise ReserveError.Conflict;
              outbox.enqueue(event.StockReserved(order_id, sku_id, qty)) or raise ReserveError.OutboxFailed;
            } on_abort(err) {
              return Err(err);
            }
            transition(res.status, ReservationStatus.Reserved, expected_version: res.version);
          }
        }
        "#;
        let ast = parse(src);
        assert_eq!(ast.rules.len(), 1);
        let r = &ast.rules[0];
        assert_eq!(r.name, "ReserveStock");
        assert_eq!(r.params.len(), 3);
        assert_eq!(r.params[2].name, "qty");
        assert_eq!(r.params[2].ty, "Quantity");
        assert_eq!(r.return_type.as_deref(), Some("Result<ReservationStatus, ReserveError>"));
        assert!(r.intent.is_some());
        let idem = r.idempotency.as_ref().expect("idempotency");
        assert!(idem.has_key);
        assert_eq!(idem.key_fields, vec!["order_id".to_string(), "sku_id".to_string()]);
        assert!(idem.has_replay_previous);
        assert_eq!(r.context_bindings.len(), 1);
        assert_eq!(r.context_bindings[0].name, "sku_before");
        assert_eq!(r.context_bindings[0].entity.as_deref(), Some("Sku"));
        let c = r.contract.as_ref().expect("contract");
        assert_eq!(c.requires.len(), 1);
        assert_eq!(c.checks.len(), 1);
        assert_eq!(c.ensures.len(), 1);
        assert_eq!(c.after_refs.len(), 1);
        assert_eq!(c.after_refs[0].base, "sku");
        assert_eq!(c.after_refs[0].field.as_deref(), Some("available_qty"));
        assert_eq!(r.effects.len(), 3);
        assert_eq!(r.effects[0].kind, "read");
        assert_eq!(r.effects[1].kind, "write");
        assert_eq!(r.effects[1].target, "db.Sku");
        assert_eq!(r.effects[1].max_rows, Some(1));
        assert!(r.effects[1].versioned);
        assert_eq!(r.effects[2].kind, "emit");
        assert_eq!(r.db_writes.len(), 1);
        assert_eq!(r.db_writes[0].entity, "Sku");
        assert_eq!(r.db_writes[0].method, "set_available");
        assert!(r.db_writes[0].args.iter().any(|(n, v)| n == "available_qty" && v == "next_qty"));
        assert_eq!(r.outbox_calls.len(), 1);
        assert_eq!(r.outbox_calls[0].event_name, "StockReserved");
        assert_eq!(r.transactions.len(), 1);
        assert!(r.transactions[0].has_on_abort);
        assert!(!r.transactions[0].has_direct_return);
        assert_eq!(r.transitions.len(), 1);
        assert_eq!(r.transitions[0].target_state, "ReservationStatus.Reserved");
        assert!(r.transitions[0].has_concurrency_guard);
    }

    #[test]
    fn transaction_direct_return_is_detected_but_on_abort_return_is_not() {
        let src = r#"
        rule Bad() {
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
              return Err(ReserveError.X);
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        let ast = parse(src);
        let tx = &ast.rules[0].transactions[0];
        assert!(tx.has_direct_return);
        assert!(tx.has_on_abort);
    }

    #[test]
    fn rule_without_impl_block_parses() {
        let ast = parse("rule A() { effects { write(db.Sku, by: sku_id); } }");
        assert_eq!(ast.rules.len(), 1);
        assert_eq!(ast.rules[0].effects.len(), 1);
    }
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，至少 `parses_full_rule_with_all_blocks` 失败（`ast.rules.len() == 0`）。

- [ ] **Step 3: 实现 rule 解析**

- `parse_rule_decl`：`rule` `Ident` `(` 参数列表 `)` 可选 `:` 返回类型（读到配平 `>` 之前的 `;`/`{`）`{` 块体 `}`。
  - 返回类型读取：从 `:` 后开始收集 token 直到 `{`（顶层），把 `Result<ReservationStatus, ReserveError>` 重建为字符串（去掉 `>`/`<` 之间的多余空格，保留 `,` 后一个空格）。
- 块体按关键字顺序解析，**顺序必须容错**（`idempotency` 出现在 `context` 之后也算合法解析，但由检查器报 E403）：
  - `intent` → 收集字符串字面量拼接为 `intent: Option<String>`。
  - `idempotency` → 解析 `key: (a, b)` / `match_fields: [x, y]` / `replay: return_previous_result` / `on_mismatch:`（忽略）。
  - `context` → 每行 `name: Type = expr;` → `ContextBinding`；`expr` 文本保留原始 token 拼接。
  - `contract` → `requires(...)` / `checks { ... }` / `ensures(...)`。
  - `effects` → `read|write|emit` 声明。
  - `impl` → 收集块内 token，扫描出写调用 / outbox / transition / transaction。
- 文本重建工具函数：`fn tokens_to_text(tokens: &[Token]) -> String`——按 token 拼接，关键符号两侧按需补空格；原型中的 `tokens_to_expr_string` 可作参考但**必须重写**以支持新增运算符。
- `impl` 扫描用「配平括号」方式提取调用：遇到 `Ident` 后跟 `.` `.` `Ident` `(`，则吃到配平的 `)` 为止，得到 `db.X.method(args)` 形态。
- 所有解析必须**不 panic**：任何 `Option` 取值都要用 `match`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: PASS，9 个测试全绿。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 rule 块解析与 impl 扫描"
```

---

### Task 5: 静态检查框架 + 状态机检查（E101 / W102）

**Files:**
- Create: `crates/hengc/src/checks/mod.rs`
- Create: `crates/hengc/src/checks/state.rs`
- Modify: `crates/hengc/src/lib.rs`
- Modify: `crates/hengc/src/ast.rs`（`RuleDecl` 需新增 `has_ensures_covering_writes` 之类的辅助信息由检查器自行推导，不改 AST）

**Interfaces:**
- Consumes: Task 3/4 的 `ProgramAst`、`RuleDecl`。
- Produces（`hengc::checks`）:
  - `pub fn check_ast(ast: &ProgramAst) -> Vec<Diagnostic>`——调度所有检查模块，返回**已排序**（按 `(line, code)`）的诊断。
  - `pub fn check_source(src: &str) -> Vec<Diagnostic>`——`Lexer` → `Parser` → `check_ast`。
  - `hengc::checks::state::check_state(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
- 状态跃迁合法性判定：目标状态必须是**某个** `state` 声明中 `transitions` 的 `to` 值之一（或该 state 的变体之一，视为允许自指？——**否**，v0.1 严格按 `transitions` 集合判定，与原型一致）。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/checks/mod.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::codes;

    fn codes_of(src: &str) -> Vec<String> {
        check_source(src).into_iter().map(|d| d.code.to_string()).collect()
    }

    #[test]
    fn detects_invalid_transition_e101() {
        let src = r#"
        state S { Pending; transitions { Pending -> Reserved; } }
        rule A() {
          impl @ai { transition(res.status, Consumed, expected_version: v); }
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E101_INVALID_TRANSITION));
        assert_eq!(diags.iter().find(|d| d.code == codes::E101_INVALID_TRANSITION).map(|d| d.line), Some(4));
    }

    #[test]
    fn detects_missing_concurrency_guard_w102() {
        let src = r#"
        state S { Pending; transitions { Pending -> Reserved; } }
        rule A() {
          impl @ai { transition(res.status, Reserved); }
        }
        "#;
        assert!(codes_of(src).iter().any(|c| c == codes::W102_MISSING_CONCURRENCY_GUARD));
    }

    #[test]
    fn valid_transition_produces_no_diagnostics() {
        let src = r#"
        state S { Pending; transitions { Pending -> Reserved; } }
        rule A() {
          impl @ai { transition(res.status, Reserved, expected_version: v); }
        }
        "#;
        assert!(check_source(src).is_empty(), "期望零诊断, 得到 {:?}", check_source(src));
    }

    #[test]
    fn diagnostics_are_sorted_by_line_then_code() {
        let src = r#"
        rule A() {
          impl @ai { transition(x, Y); transition(a, B); }
        }
        "#;
        let diags = check_source(src);
        let keys: Vec<(usize, &str)> = diags.iter().map(|d| (d.line, d.code)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn empty_source_produces_no_diagnostics() {
        assert!(check_source("").is_empty());
        assert!(check_source("// 只有注释\n").is_empty());
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc checks`
Expected: FAIL，编译错误 `cannot find module checks`。

- [ ] **Step 3: 实现 `checks/mod.rs`**

```rust
//! 静态检查调度。所有检查模块只读 AST，产出 `Diagnostic`。

pub mod state;

use crate::ast::ProgramAst;
use crate::diagnostic::Diagnostic;
use crate::lexer::Lexer;
use crate::parser::Parser;

/// 对已解析的程序执行全部静态检查，返回按 `(line, code)` 排序的诊断。
pub fn check_ast(ast: &ProgramAst) -> Vec<Diagnostic> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    state::check_state(ast, &mut diags);
    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));
    diags
}

/// 对源文本执行词法、语法与静态检查。
pub fn check_source(src: &str) -> Vec<Diagnostic> {
    let tokens = Lexer::new(src).tokenize();
    let ast = Parser::new(tokens).parse_program();
    check_ast(&ast)
}
```

> 本任务只注册 `state` 模块。后续 Task 6/7/8/9 各自在 `checks/mod.rs` 中追加 `pub mod <name>;` 与对应的 `check_<name>(ast, &mut diags);` 调用行。

- [ ] **Step 4: 实现 `checks/state.rs`**

```rust
//! 状态机检查：E101 非法跃迁、W102 缺并发守卫。

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};

pub fn check_state(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    let allowed_targets: Vec<&str> = ast
        .states
        .iter()
        .flat_map(|s| s.transitions.iter().map(|t| t.to.as_str()))
        .collect();

    for rule in &ast.rules {
        for tr in &rule.transitions {
            if !allowed_targets.is_empty() && !allowed_targets.contains(&tr.target_state.as_str()) {
                diags.push(Diagnostic::error(
                    codes::E101_INVALID_TRANSITION,
                    &rule.name,
                    tr.line,
                    format!(
                        "目标状态 '{}' 不在已声明的合法跃迁集合 {:?} 中",
                        tr.target_state, allowed_targets
                    ),
                ));
            }
            if !tr.has_concurrency_guard {
                diags.push(Diagnostic::warn(
                    codes::W102_MISSING_CONCURRENCY_GUARD,
                    &rule.name,
                    tr.line,
                    "transition 缺少 expected_version 或 when 并发守卫",
                ));
            }
        }
    }
}
```

- [ ] **Step 5: 在 `lib.rs` 加入 `pub mod checks;`**

- [ ] **Step 6: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc checks`
Expected: PASS，5 个测试全绿。

- [ ] **Step 7: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现检查调度框架与状态机检查"
```

---

### Task 6: effects 检查（E201 / E202）

**Files:**
- Create: `crates/hengc/src/checks/effects.rs`

**Interfaces:**
- Consumes: `ProgramAst`、`RuleDecl.effects`、`RuleDecl.db_writes`、`RuleDecl.outbox_calls`。
- Produces: `hengc::checks::effects::check_effects(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
- 判定规则：
  - impl 中的 `db.<Entity>.<method>(...)` 必须在 `effects` 中有 `write(db.<Entity>)` 声明，否则 **E201**（行号 = 该写调用所在行）。
  - impl 中的 `outbox.enqueue(event.<Name>(...))` 必须在 `effects` 中有 `emit(event.<Name>)` 声明，否则 **E201**。
  - 写方法名含 `all` 或 `many`（如 `delete_all`、`update_many`）→ **E202**。
  - `effects` 中声明 `write` 但 impl 中没有对应写调用 → **不报错**（v0.1 不检查声明冗余；W 级冗余检查留 v0.2）。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/checks/effects.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_undeclared_write_e201() {
        let src = r#"
        rule A() {
          effects { read(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        let diags = check_source(src);
        let d = diags.iter().find(|d| d.code == codes::E201_UNDECLARED_EFFECT).expect("应有 E201");
        assert_eq!(d.rule, "A");
        assert_eq!(d.line, 4);
    }

    #[test]
    fn detects_undeclared_outbox_event_e201() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { outbox.enqueue(event.StockReserved(order_id)); }
        }
        "#;
        assert!(check_source(src).iter().any(|d| d.code == codes::E201_UNDECLARED_EFFECT));
    }

    #[test]
    fn declared_write_passes() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id, max_rows: 1); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        assert!(check_source(src).is_empty());
    }

    #[test]
    fn detects_scope_exceeded_e202() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.delete_all(); }
        }
        "#;
        assert!(check_source(src).iter().any(|d| d.code == codes::E202_EFFECT_SCOPE_EXCEEDED));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc effects`
Expected: FAIL，编译错误 `cannot find function check_effects` / `cannot find module effects`。

- [ ] **Step 3: 实现 `checks/effects.rs`**

实现 `check_effects`：

```rust
pub fn check_effects(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        for wr in &rule.db_writes {
            let expected = format!("db.{}", wr.entity);
            let declared = rule.effects.iter().any(|e| e.kind == "write" && e.target == expected);
            if !declared {
                diags.push(Diagnostic::error(
                    codes::E201_UNDECLARED_EFFECT,
                    &rule.name,
                    wr.line,
                    format!("写操作 db.{}.{}() 未在 effects 中声明 write({})", wr.entity, wr.method, expected),
                ));
            }
            if wr.method.contains("all") || wr.method.contains("many") {
                diags.push(Diagnostic::error(
                    codes::E202_EFFECT_SCOPE_EXCEEDED,
                    &rule.name,
                    wr.line,
                    format!("方法 '{}' 可能超出单行写范围", wr.method),
                ));
            }
        }
        for ob in &rule.outbox_calls {
            let declared = rule.effects.iter().any(|e| {
                e.kind == "emit" && (e.target == format!("event.{}", ob.event_name) || e.target == ob.event_name)
            });
            if !declared {
                diags.push(Diagnostic::error(
                    codes::E201_UNDECLARED_EFFECT,
                    &rule.name,
                    ob.line,
                    format!("outbox 事件 '{}' 未在 effects 中声明 emit(event.{})", ob.event_name, ob.event_name),
                ));
            }
        }
    }
}
```

- [ ] **Step 4: 在 `checks/mod.rs` 注册 effects 模块**

在 `checks/mod.rs` 顶部加 `pub mod effects;`，并在 `check_ast` 的 `state::check_state` 之后加一行 `effects::check_effects(ast, &mut diags);`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc effects`
Expected: PASS，4 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 effects 白名单检查"
```

---

### Task 7: 事务检查（E301）

**Files:**
- Create: `crates/hengc/src/checks/transaction.rs`

**Interfaces:**
- Consumes: `RuleDecl.transactions`。
- Produces: `hengc::checks::transaction::check_transactions(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
- 判定规则：
  - `transaction` 块内出现 `return` → **E301**（行号 = transaction 块起始行）。
  - `transaction` 块缺 `on_abort` → **E301**（同一行号，同一码，两条独立消息）。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/checks/transaction.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_direct_return_in_transaction_e301() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
              return Err(ReserveError.X);
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E301_UNSAFE_TRANSACTION_EXIT && d.message.contains("return")));
    }

    #[test]
    fn detects_missing_on_abort_e301() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
            }
          }
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E301_UNSAFE_TRANSACTION_EXIT && d.message.contains("on_abort")));
    }

    #[test]
    fn well_formed_transaction_passes() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        assert!(check_source(src).is_empty(), "得到 {:?}", check_source(src));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc transaction`
Expected: FAIL，编译错误 `cannot find module transaction`。

- [ ] **Step 3: 实现 `checks/transaction.rs`**

```rust
//! 事务安全检查：E301。

use crate::ast::ProgramAst;
use crate::diagnostic::{codes, Diagnostic};

pub fn check_transactions(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        for tx in &rule.transactions {
            if tx.has_direct_return {
                diags.push(Diagnostic::error(
                    codes::E301_UNSAFE_TRANSACTION_EXIT,
                    &rule.name,
                    tx.line,
                    "transaction 块内禁止直接使用 return，请改用 raise 触发回滚",
                ));
            }
            if !tx.has_on_abort {
                diags.push(Diagnostic::error(
                    codes::E301_UNSAFE_TRANSACTION_EXIT,
                    &rule.name,
                    tx.line,
                    "transaction 块缺少 on_abort 回滚出口",
                ));
            }
        }
    }
}
```

- [ ] **Step 4: 在 `checks/mod.rs` 注册 transaction 模块**

在 `checks/mod.rs` 顶部加 `pub mod transaction;`，并在 `check_ast` 中 `effects::check_effects` 之后加一行 `transaction::check_transactions(ast, &mut diags);`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc transaction`
Expected: PASS，3 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现事务安全检查 E301"
```

---

### Task 8: 契约检查（E401 / E402 / E405 / W103）

**Files:**
- Create: `crates/hengc/src/checks/contract.rs`

**Interfaces:**
- Consumes: `RuleDecl.contract`、`RuleDecl.context_bindings`、`RuleDecl.db_writes`、`RuleDecl.effects`。
- Produces: `hengc::checks::contract::check_contract(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
- 判定规则：
  - **E402**：`context` 绑定的表达式中出现写方法（方法名属于 `insert`/`update`/`delete`/`set_*`/`*_all`/`*_many`，或表达式里出现 `db.<E>.insert`/`get_or_init`/`upsert`/`set_*`）→ 报错，行号 = 该 context 绑定行。
  - **E405**：`ensures` 中出现 `X_after` 引用，但 impl 中**没有**对 `X` 对应实体的写调用 → 报错（after 值无从合成），行号 = `ensures` 行。
  - **E401**：`ensures` 出现 `result.is_err()` 但该 ensures 表达式中**不含**任何 `X_before` 引用 → 报错（失败路径未保持 before 快照），行号 = `ensures` 行。
  - **E401**（第二类）：`ensures` 引用的 `X_after.field` 中，`field` 不在 impl 对 `X` 的写调用参数名集合里（且该写调用没有同名字段参数）→ 报错「after 字段不可验证」，行号 = `ensures` 行。
  - **W103**：rule 有 `effects` 中的 `write` 声明，但 `contract` 缺失或 `ensures` 为空 → 警告，行号 = rule 声明行。
  - `X` 与实体的对应：`X_before` 的 `X` 对应 `context` 中同名绑定，其 `entity` 为实体名。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/checks/contract.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_context_side_effect_e402() {
        let src = r#"
        rule A() {
          context { res_before = db.StockReservation.get_or_init(order_id, sku_id); }
          impl @ai {}
        }
        "#;
        assert!(check_source(src).iter().any(|d| d.code == codes::E402_CONTEXT_SIDE_EFFECT));
    }

    #[test]
    fn detects_missing_after_write_e405() {
        let src = r#"
        rule A() {
          contract { ensures(result.is_ok() implies wallet_after.balance == 100); }
          effects { write(db.Account, by: account_id); }
          impl @ai {}
        }
        "#;
        assert!(check_source(src).iter().any(|d| d.code == codes::E405_AFTER_SNAPSHOT_MISSING));
    }

    #[test]
    fn detects_unpreserved_error_path_e401() {
        let src = r#"
        rule A() {
          contract { ensures(result.is_err() implies wallet_after.balance == 0); }
          effects { write(db.Account, by: account_id); }
          impl @ai {}
        }
        "#;
        assert!(check_source(src).iter().any(|d| d.code == codes::E401_CONTRACT_UNVERIFIABLE));
    }

    #[test]
    fn detects_unverifiable_after_field_e401() {
        let src = r#"
        rule A() {
          context { sku_before = db.Sku.get(sku_id); }
          contract {
            ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
            ensures(result.is_err() implies sku_before.available_qty == sku_before.available_qty);
          }
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, version: v); }
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E401_CONTRACT_UNVERIFIABLE && d.message.contains("available_qty")));
    }

    #[test]
    fn warns_missing_ensures_w103() {
        let src = r#"
        rule A() {
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        assert!(check_source(src).iter().any(|d| d.code == codes::W103_MISSING_ENSURES));
    }

    #[test]
    fn complete_contract_passes() {
        let src = r#"
        rule A() {
          context { sku_before = db.Sku.get(sku_id); }
          contract {
            ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
            ensures(result.is_err() implies sku_before.available_qty == sku_before.available_qty);
          }
          effects { write(db.Sku, by: sku_id); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: q); }
        }
        "#;
        assert!(check_source(src).is_empty(), "得到 {:?}", check_source(src));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc contract`
Expected: FAIL，编译错误 `cannot find module contract`。

- [ ] **Step 3: 实现 `checks/contract.rs`**

实现要点：

- 写方法判定辅助：`fn is_write_method(m: &str) -> bool`——`m.starts_with("set_") || m.starts_with("insert") || m.starts_with("update") || m.starts_with("delete") || m.ends_with("_all") || m.ends_with("_many") || m == "upsert" || m == "get_or_init"`。
- `X_after` → 实体的映射：遍历 `rule.context_bindings`，取 `name` 以 `_before` 结尾者，前缀即 `X`，`entity` 为实体名。
- after 字段合成：对 `X` 的写调用集合 = `rule.db_writes` 中 `entity` 等于 `X` 的实体名者；其 `args` 的名字集合即「可合成的字段」。
- E401 第二类判定：`after_ref.field` 为 `Some(f)` 且 `f` 不在可合成字段集合中 → 报错。
- E401 第一类判定：ensures 文本含 `is_err()` 且不含 `_before` → 报错。
- E405 判定：`after_ref.base` 对应的 `X` 若在写调用集合中不存在 → 报错。
- W103 判定：`rule.effects` 中存在 `kind == "write"` 且（`rule.contract` 为 `None` 或 `contract.ensures` 为空）→ 警告，行号 = `rule.line`。

- [ ] **Step 4: 在 `checks/mod.rs` 注册 contract 模块**

在 `checks/mod.rs` 顶部加 `pub mod contract;`，并在 `check_ast` 中 `transaction::check_transactions` 之后加一行 `contract::check_contract(ast, &mut diags);`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc contract`
Expected: PASS，6 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现契约检查 E401/E402/E405/W103"
```

---

### Task 9: 幂等检查（E403）

**Files:**
- Create: `crates/hengc/src/checks/idempotency.rs`

**Interfaces:**
- Consumes: `RuleDecl.idempotency`、`RuleDecl.params`。
- Produces: `hengc::checks::idempotency::check_idempotency(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
- 判定规则（各报一条独立诊断，行号 = idempotency 块行）：
  - `idempotency` 出现在 `context` 之后 → E403「必须早于 context 声明」。
  - `idempotency` 缺 `key:` → E403「缺少 key」。
  - `key` 中的字段名不在 rule 参数名列表中 → E403「key 字段必须出现在函数签名中」。
  - `replay` 不是 `return_previous_result` → E403「replay 策略必须是 return_previous_result」。
  - **幂等块缺失本身不报错**（rule 可以不幂等）——但若 rule 有 `effects` 写声明且无幂等块，不在 v0.1 报 W 级（留 v0.2）。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/checks/idempotency.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    fn e403_count(src: &str) -> usize {
        check_source(src).iter().filter(|d| d.code == codes::E403_IDEMPOTENCY_ORDER).count()
    }

    #[test]
    fn detects_idempotency_after_context() {
        let src = r#"
        rule A() {
          context { sku_before = db.Sku.get(sku_id); }
          idempotency { key: (order_id, sku_id); replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn detects_missing_key() {
        let src = r#"
        rule A() {
          idempotency { replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn detects_key_field_not_in_signature() {
        let src = r#"
        rule A(sku_id: SkuId) {
          idempotency { key: (order_id, sku_id); replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert!(e403_count(src) >= 1);
    }

    #[test]
    fn valid_idempotency_passes() {
        let src = r#"
        rule A(order_id: OrderId, sku_id: SkuId) {
          idempotency { key: (order_id, sku_id); replay: return_previous_result; }
          impl @ai {}
        }
        "#;
        assert_eq!(e403_count(src), 0);
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc idempotency`
Expected: FAIL，编译错误 `cannot find module idempotency`。

- [ ] **Step 3: 实现 `checks/idempotency.rs`**

实现 `check_idempotency`：按 `IdempotencyDecl` 的 `has_key`/`key_fields`/`has_replay_previous`/`appeared_after_context` 与 `rule.params` 的名字集合判定，逐条 push E403。

- [ ] **Step 4: 在 `checks/mod.rs` 注册 idempotency 模块**

在 `checks/mod.rs` 顶部加 `pub mod idempotency;`，并在 `check_ast` 中 `contract::check_contract` 之后加一行 `idempotency::check_idempotency(ast, &mut diags);`。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc idempotency`
Expected: PASS，4 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现幂等检查 E403"
```

---

### Task 10: 类型检查（E501 / E502 / E503）

**Files:**
- Create: `crates/hengc/src/types.rs`
- Modify: `crates/hengc/src/checks/mod.rs`（加入类型检查调度）
- Modify: `crates/hengc/src/lib.rs`

**Interfaces:**
- Consumes: `ProgramAst.types`、`ProgramAst.schemas`、`RuleDecl.params`。
- Produces（`hengc::types`）:
  - `pub struct TypeTable { pub types: HashMap<String, TypeKind>, pub schemas: HashMap<String, SchemaDecl> }`。
  - `pub fn build_type_table(ast: &ProgramAst) -> TypeTable`。
  - `pub fn check_types(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
- 判定规则：
  - **E503**：rule 参数类型名既不是内置类型（`Int`/`UInt`/`Bool`/`String`/`Bytes`/`Decimal`/`Timestamp`/`Duration`/`Option`/`Result`/`List`/`Map`/`Id`），也不是已声明的 `type`，也不是 `schema` 中的实体名 → E503，行号 = 参数行（无参数行信息时用 rule 行）。
  - **E503**：`schema` 字段类型名未知 → E503，行号 = 字段行。
  - **E502**：rule 参数的**字面量默认值**违反其类型的 refinement（`Int(min:)`/`max:`）→ E502。v0.1 只检查形如 `qty: Quantity = 0` 的默认值。
  - **E501**：rule 参数类型名是 `type` 别名且别名目标类型不存在 → E501（类型不匹配/无法解析），行号 = 参数行。
- `Id<X>`：其中 `X` 必须是已知 schema 实体，否则 E503。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/types.rs` 建文件并先放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_undeclared_param_type_e503() {
        let src = "rule A(x: MysteryType) { impl @ai {} }";
        assert!(check_source(src).iter().any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn detects_undeclared_schema_field_type_e503() {
        let src = "schema { Sku { id: NotAType; } }";
        assert!(check_source(src).iter().any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn detects_refinement_violation_in_default_e502() {
        let src = "type Quantity = Int(min: 1); rule A(qty: Quantity = 0) { impl @ai {} }";
        assert!(check_source(src).iter().any(|d| d.code == codes::E502_REFINEMENT_VIOLATION));
    }

    #[test]
    fn known_types_pass() {
        let src = r#"
        type Quantity = Int(min: 1);
        type SkuId = Id<Sku>;
        schema { Sku { id: SkuId; } }
        rule A(qty: Quantity, id: SkuId, other: Option<Sku>, r: Result<Int, String>) { impl @ai {} }
        "#;
        let diags = check_source(src);
        assert!(diags.is_empty(), "得到 {:?}", diags);
    }

    #[test]
    fn alias_to_unknown_type_is_e501() {
        let src = "type A = Missing; rule A(x: A) { impl @ai {} }";
        assert!(check_source(src).iter().any(|d| d.code == codes::E501_TYPE_MISMATCH));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc types`
Expected: FAIL，编译错误 `cannot find module types`。

- [ ] **Step 3: 实现 `types.rs`**

- `build_type_table`：把 `ast.types` 按名字放进 `types`，`ast.schemas` 按实体名放进 `schemas`。
- 内置类型名集合：`Int`、`UInt`、`Bool`、`String`、`Bytes`、`Decimal`、`Timestamp`、`Duration`、`Option`、`Result`、`List`、`Map`、`Id`。含泛型参数的（`Option<T>`、`Result<T,E>`、`List<T>`、`Map<K,V>`、`Id<T>`）取尖括号内的名字判定。
- `check_types`：
  1. 遍历 `ast.schemas` 的字段，字段类型名未知 → E503（行号 = `field.line`）。
  2. 遍历 `ast.rules` 的参数，参数类型名未知 → E503（行号 = `rule.line`，v0.1 参数不单独记行）。
  3. 别名解析：`TypeKind::Alias { target }` 的 target 不在 `types` 且不是内置 → E501（行号 = 声明该别名的 rule 参数行；若别名未被使用则报在别名声明行——v0.1 统一报在 rule 行）。
  4. `TypeKind::Id { entity }` 的 entity 不在 `schemas` → E503。
  5. 默认值 refinement 检查：解析 `rule.params` 的默认值文本（Task 4 需把参数默认值记入 `Param`，字段名 `default: Option<i64>`），若类型 refinement 有 `min`/`max` 且默认值越界 → E502。

- [ ] **Step 4: 扩展 `Param` 记录默认值**

在 `crates/hengc/src/ast.rs` 的 `Param` 增加 `pub default: Option<i64>`；在 `crates/hengc/src/parser.rs` 的参数解析中，若 `Ident` 后跟 `=` 再跟 `NumberLit`，记录数值。

- [ ] **Step 5: 在 `checks/mod.rs` 与 `lib.rs` 接入类型检查**

`checks/mod.rs` 顶部加 `pub mod types;` 不需要（类型检查在 `hengc::types` 顶层模块），只需在 `check_ast` 中、`state::check_state` 之前加一行 `crate::types::check_types(ast, &mut diags);`。
`lib.rs` 追加 `pub mod types;`。

- [ ] **Step 6: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS，全部测试绿（含前面各任务的测试）。

- [ ] **Step 7: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现类型检查 E501/E502/E503"
```

---

### Task 11: CLI（`hengc check`）与 JSON 输出

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/cli.rs`

**Interfaces:**
- Consumes: `hengc::checks::check_source`、`hengc::diagnostic::Diagnostic`。
- Produces: CLI 契约——
  - `hengc check <文件>...`：检查给定文件；无参数时检查当前目录下的 `*.heng`（递归）。
  - `hengc check --format json <文件>...`：输出 JSON。
  - `hengc check --format text <文件>...`（默认）：每行一条诊断，格式 `[line N] [error] CODE (rule): message`。
  - 退出码：有 Error 级诊断 → `1`；只有 Warn → `0`；无诊断 → `0`；用法错误（无文件可检查）→ `2`。
  - JSON 输出结构（**字段顺序固定**）：
    ```json
    {"diagnostics":[{"code":"E201_UNDECLARED_EFFECT","severity":"error","rule":"A","line":4,"message":"..."}],"summary":{"errors":1,"warnings":0}}
    ```

- [ ] **Step 1: 写失败的端到端测试**

创建 `crates/hengc/tests/cli.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn write_tmp(name: &str, content: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("hengc-cli-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

#[test]
fn clean_file_exits_zero_and_prints_nothing() {
    let p = write_tmp("clean.heng", "type Quantity = Int(min: 1);\n");
    let out = hengc().args(["check", p.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
}

#[test]
fn error_diagnostics_exit_one() {
    let p = write_tmp("bad.heng", "rule A() { effects { read(db.Sku, by: id); } impl @ai { db.Sku.set_available(id: id, qty: q); } }");
    let out = hengc().args(["check", p.to_str().unwrap()]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("E201_UNDECLARED_EFFECT"), "{}", stdout);
}

#[test]
fn json_output_is_stable_and_parseable() {
    let p = write_tmp("bad2.heng", "rule A() { effects { read(db.Sku, by: id); } impl @ai { db.Sku.set_available(id: id, qty: q); } }");
    let out = hengc().args(["check", "--format", "json", p.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("JSON 可解析");
    assert_eq!(v["summary"]["errors"], 1);
    assert_eq!(v["diagnostics"][0]["code"], "E201_UNDECLARED_EFFECT");
    assert_eq!(v["diagnostics"][0]["severity"], "error");
    assert_eq!(v["diagnostics"][0]["rule"], "A");
    // 稳定性：两次运行输出逐字节一致
    let out2 = hengc().args(["check", "--format", "json", p.to_str().unwrap()]).output().unwrap();
    assert_eq!(stdout.as_bytes(), out2.stdout.as_bytes());
}

#[test]
fn no_arguments_in_empty_dir_is_usage_error() {
    let dir = std::env::temp_dir().join("hengc-cli-empty");
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(&dir).unwrap() {
        let _ = std::fs::remove_file(e.unwrap().path());
    }
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(&dir);
    let out = c.arg("check").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cli`
Expected: FAIL，CLI 尚未实现（当前 `main` 直接 exit 0，测试断言失败）。

- [ ] **Step 3: 实现 CLI**

`crates/hengc/src/main.rs` 完整内容：

```rust
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hengc::checks::check_source;
use hengc::diagnostic::{Diagnostic, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Json,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("hengc: {}", msg);
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.is_empty() {
        return Err("用法: hengc check [--format text|json] <文件>...".to_string());
    }
    let mut idx = 0;
    if args[0] != "check" {
        return Err(format!("未知子命令 '{}'，仅支持 check", args[0]));
    }
    idx += 1;
    let mut format = Format::Text;
    while idx < args.len() {
        match args[idx].as_str() {
            "--format" => {
                idx += 1;
                let v = args.get(idx).ok_or_else(|| "--format 需要取值".to_string())?;
                format = match v.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    other => return Err(format!("未知格式 '{}'", other)),
                };
                idx += 1;
            }
            other => break,
        }
    }
    let paths: Vec<String> = args[idx..].to_vec();
    let files = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        let mut v = Vec::new();
        for p in &paths {
            v.push(PathBuf::from(p));
        }
        v
    };
    if files.is_empty() {
        return Err("没有可检查的 .heng 文件".to_string());
    }

    let mut diags: Vec<Diagnostic> = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
        for d in check_source(&src) {
            diags.push(d);
        }
    }
    diags.sort_by(|a, b| a.line.cmp(&b.line).then(a.code.cmp(b.code)));

    let errors = diags.iter().filter(|d| d.severity == Severity::Error).count();
    let warnings = diags.len() - errors;

    match format {
        Format::Text => {
            for d in &diags {
                println!(
                    "[line {}] [{}] {} ({}): {}",
                    d.line,
                    d.severity.as_str(),
                    d.code,
                    d.rule,
                    d.message
                );
            }
        }
        Format::Json => {
            let items: Vec<serde_json::Value> = diags
                .iter()
                .map(|d| {
                    serde_json::json!({
                        "code": d.code,
                        "severity": d.severity.as_str(),
                        "rule": d.rule,
                        "line": d.line,
                        "message": d.message,
                    })
                })
                .collect();
            let out = serde_json::json!({
                "diagnostics": items,
                "summary": { "errors": errors, "warnings": warnings },
            });
            println!("{}", serde_json::to_string(&out).map_err(|e| e.to_string())?);
        }
    }

    if errors > 0 {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::from(0))
    }
}

fn collect_heng_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(collect_heng_files(&p));
        } else if p.extension().and_then(|s| s.to_str()) == Some("heng") {
            out.push(p);
        }
    }
    out.sort();
    out
}
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test cli`
Expected: PASS，4 个测试全绿。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 hengc check CLI 与 JSON 诊断输出"
```

---

### Task 12: 示例集与端到端回归

**Files:**
- Create: `examples/valid_reserve_stock.heng`
- Create: `examples/e101_invalid_transition.heng`
- Create: `examples/e201_undeclared_effect.heng`
- Create: `examples/e301_unsafe_transaction_exit.heng`
- Create: `examples/e405_after_snapshot_missing.heng`
- Create: `examples/malformed.heng`
- Create: `crates/hengc/tests/examples.rs`

**Interfaces:**
- Consumes: `hengc::checks::check_source`、`hengc::diagnostic::codes`。
- Produces: 每个示例文件对应一组确定的诊断码期望（测试中以 `(文件名, 期望码列表)` 表驱动）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/examples.rs`：

```rust
use std::path::Path;

use hengc::checks::check_source;
use hengc::diagnostic::codes;

fn example(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读取 {} 失败: {}", p.display(), e))
}

fn codes_in(name: &str) -> Vec<String> {
    check_source(&example(name)).into_iter().map(|d| d.code.to_string()).collect()
}

#[test]
fn valid_reserve_stock_has_no_diagnostics() {
    let diags = check_source(&example("valid_reserve_stock.heng"));
    assert!(diags.is_empty(), "期望零诊断, 得到 {:#?}", diags);
}

#[test]
fn e101_example_reports_invalid_transition() {
    assert!(codes_in("e101_invalid_transition.heng").contains(&codes::E101_INVALID_TRANSITION.to_string()));
}

#[test]
fn e201_example_reports_undeclared_effect() {
    assert!(codes_in("e201_undeclared_effect.heng").contains(&codes::E201_UNDECLARED_EFFECT.to_string()));
}

#[test]
fn e301_example_reports_unsafe_transaction_exit() {
    assert!(codes_in("e301_unsafe_transaction_exit.heng").contains(&codes::E301_UNSAFE_TRANSACTION_EXIT.to_string()));
}

#[test]
fn e405_example_reports_missing_after_snapshot() {
    assert!(codes_in("e405_after_snapshot_missing.heng").contains(&codes::E405_AFTER_SNAPSHOT_MISSING.to_string()));
}

#[test]
fn malformed_example_does_not_panic() {
    let _ = check_source(&example("malformed.heng"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test examples`
Expected: FAIL，panic「读取 examples/valid_reserve_stock.heng 失败: No such file or directory」。

- [ ] **Step 3: 创建示例文件**

`examples/valid_reserve_stock.heng`：

```
type SkuId = Id<Sku>;
type OrderId = Id<Order>;
type Quantity = Int(min: 1);
type StockQty = Int(min: 0);

schema {
  Sku {
    id: SkuId;
    available_qty: StockQty;
    version: Int;
  }
  StockReservation {
    order_id: OrderId;
    sku_id: SkuId;
    qty: Quantity;
    status: ReservationStatus;
    version: Int;
  }
}

state ReservationStatus {
  Pending;
  Reserved;
  Released;
  Consumed;

  transitions {
    Pending -> Reserved;
    Pending -> Released;
    Reserved -> Consumed;
    Reserved -> Released;
  }
}

rule ReserveStock(
  sku_id: SkuId,
  order_id: OrderId,
  qty: Quantity
): Result<ReservationStatus, ReserveError> {
  intent {
    "按订单与商品幂等锁定库存；在单一事务内完成扣库、预占状态跃迁与 outbox 事件入队。"
  }

  idempotency {
    key: (order_id, sku_id);
    match_fields: [qty];
    replay: return_previous_result;
  }

  context {
    sku_before: Option<Sku> = db.Sku.get(sku_id);
    res_before: Option<StockReservation> = db.StockReservation.get(order_id, sku_id);
  }

  contract {
    requires(qty >= 1);

    checks {
      sku_before.is_some();
    }

    ensures(result.is_ok() implies
      sku_after.available_qty == sku_before.available_qty - qty);
    ensures(result.is_err() implies
      sku_before.available_qty == sku_before.available_qty);
  }

  effects {
    read(db.Sku, by: sku_id);
    read(db.StockReservation, by: (order_id, sku_id));
    write(db.Sku, by: sku_id, max_rows: 1, versioned);
    write(db.StockReservation, by: (order_id, sku_id), max_rows: 1, versioned);
    emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
  }

  impl @ai {
    let sku = match (sku_before) {
      Some(s) => s,
      None => return Err(ReserveError.SkuNotFound),
    };

    let next_qty: StockQty = sku.available_qty.checked_sub(qty) or {
      return Err(ReserveError.InsufficientStock);
    };

    transaction {
      db.Sku.set_available(id: sku_id, available_qty: next_qty, expected_version: sku.version)
        or raise ReserveError.Conflict;
      outbox.enqueue(event.StockReserved(order_id, sku_id, qty))
        or raise ReserveError.OutboxFailed;
    } on_abort(err) {
      return Err(err);
    }

    return Ok(ReservationStatus.Reserved);
  }
}
```

`examples/e101_invalid_transition.heng`：

```
state ReservationStatus {
  Pending;
  Reserved;

  transitions {
    Pending -> Reserved;
  }
}

rule BadTransition() {
  effects { write(db.StockReservation, by: order_id); }
  impl @ai {
    transaction {
      db.StockReservation.insert(order_id: order_id)
        or raise ReserveError.Conflict;
    } on_abort(err) {
      return Err(err);
    }
    transition(res.status, Consumed, expected_version: res.version);
  }
}
```

`examples/e201_undeclared_effect.heng`：

```
rule UndeclaredWrite() {
  effects {
    read(db.Sku, by: sku_id);
  }
  impl @ai {
    db.Sku.set_available(id: sku_id, available_qty: next_qty);
  }
}
```

`examples/e301_unsafe_transaction_exit.heng`：

```
rule UnsafeExit() {
  effects {
    write(db.Sku, by: sku_id, max_rows: 1);
  }
  impl @ai {
    transaction {
      db.Sku.set_available(id: sku_id, available_qty: next_qty)
        or raise ReserveError.Conflict;
      return Err(ReserveError.Conflict);
    } on_abort(err) {
      return Err(err);
    }
  }
}
```

`examples/e405_after_snapshot_missing.heng`：

```
rule MissingAfterContract() {
  contract {
    ensures(result.is_ok() implies wallet_after.balance == 100);
  }
  effects {
    write(db.Account, by: account_id);
  }
  impl @ai {
    db.Account.set_balance(id: account_id, balance: next_balance);
  }
}
```

`examples/malformed.heng`：

```
rule Broken( {
  context {
    sku_before = db.Sku.get(sku_id
  effects {
    write(db.Sku by sku_id
  impl @ai {
    transaction {
      db.Sku.set_available(id: sku_id
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test examples`
Expected: PASS，6 个测试全绿。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: 添加示例集与端到端回归测试"
```

---

### Task 13: 规范文档同步与诊断码表一致性测试

**Files:**
- Modify: `../design/spec-v0.1.md`
- Modify: `../design/positioning.md`
- Create: `crates/hengc/tests/spec_sync.rs`

**Interfaces:**
- Consumes: `hengc::diagnostic::ALL_CODES`。
- Produces: 测试 `spec_sync.rs` 断言规范文档中的诊断码表与 `ALL_CODES` 完全一致（双向：文档有的码必须在代码里，代码有的码必须在文档里）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/spec_sync.rs`：

```rust
use std::collections::HashSet;
use std::path::Path;

use hengc::diagnostic::ALL_CODES;

fn spec_text() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../design/spec-v0.1.md");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读取 {} 失败: {}", p.display(), e))
}

#[test]
fn spec_diagnostic_table_matches_code_registry() {
    let text = spec_text();
    let mut in_doc: HashSet<String> = HashSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        for cell in trimmed.split('|') {
            let cell = cell.trim().trim_matches('`');
            if (cell.starts_with('E') || cell.starts_with('W'))
                && cell.chars().nth(1).map(|c| c.is_ascii_digit()).unwrap_or(false)
                && cell.contains('_')
            {
                in_doc.insert(cell.to_string());
            }
        }
    }
    let in_code: HashSet<String> = ALL_CODES.iter().map(|c| c.to_string()).collect();
    let missing_in_doc: Vec<&String> = in_code.difference(&in_doc).collect();
    let missing_in_code: Vec<&String> = in_doc.difference(&in_code).collect();
    assert!(missing_in_doc.is_empty(), "代码中存在但规范未记录: {:?}", missing_in_doc);
    assert!(missing_in_code.is_empty(), "规范中存在但代码未实现: {:?}", missing_in_code);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_sync`
Expected: FAIL，规范文档只有 4 条诊断码，报「代码中存在但规范未记录」。

- [ ] **Step 3: 更新规范文档的诊断码表**

把 `../design/spec-v0.1.md` 第 4 节的表格替换为下表（保留原有 4 条并补全 13 条，顺序按编号）：

| **诊断编号** | **级别** | **触发条件** | **纠正方向** |
|---|---|---|---|
| `E101_INVALID_TRANSITION` | ERROR | `transition` 的目标状态不在 `state.transitions` 合法跃迁集合内 | 修正目标状态或补充合法状态跃迁定义 |
| `W102_MISSING_CONCURRENCY_GUARD` | WARN | `transition` 缺少 `expected_version` 或 `when` 并发守卫 | 补充版本/条件校验以防并发覆盖 |
| `W103_MISSING_ENSURES` | WARN | rule 声明了 `write` 效果但 `contract` 缺少 `ensures` | 补写写后不变量，让契约覆盖数据变更 |
| `E201_UNDECLARED_EFFECT` | ERROR | `impl` / `transaction` 调用了 `effects` 白名单外的写操作或 Outbox 事件 | 在 `effects` 中显式声明对应读/写/事件能力 |
| `E202_EFFECT_SCOPE_EXCEEDED` | ERROR | 出现 `all` / `many` 等可能超出单行写范围的操作 | 收敛为精确主键与单行/受控范围操作 |
| `E301_UNSAFE_TRANSACTION_EXIT` | ERROR | `transaction` 块内直接 `return`，或缺少 `on_abort` 回滚出口 | 改用 `raise` 触发事务回滚并补齐 `on_abort` |
| `E401_CONTRACT_UNVERIFIABLE` | ERROR | `ensures` 引用了无法获得的 after 字段，或失败路径未保持 before 快照 | 对齐写操作参数与 after 引用；在失败分支保留 `*_before` 约束 |
| `E402_CONTEXT_SIDE_EFFECT` | ERROR | `context` 中出现写/初始化类操作 | 上下文只做只读快照，副作用移到 `impl` 的 `transaction` 内 |
| `E403_IDEMPOTENCY_ORDER` | ERROR | `idempotency` 声明晚于 `context`、缺少 `key`、`key` 字段不在函数签名中，或 `replay` 策略非法 | 把 `idempotency` 提前声明，补齐签名内 key 字段与 `replay: return_previous_result` |
| `E405_AFTER_SNAPSHOT_MISSING` | ERROR | `ensures` 引用的 `*_after` 没有对应的写操作，after 值无从合成 | 在 `impl` 中补上对应写操作，或删除该 `ensures` |
| `E501_TYPE_MISMATCH` | ERROR | 类型别名指向未知类型 | 修正别名目标或补齐类型声明 |
| `E502_REFINEMENT_VIOLATION` | ERROR | 字面量默认值违反精炼类型约束 | 修正字面量或放宽 refinement 约束 |
| `E503_UNDECLARED_NAME` | ERROR | 引用了未声明的类型、schema 实体或 `Id<T>` 的实体 | 补齐 `type` / `schema` 声明 |

同时在同一文档第 3.2 节「关键语义约定」中补两条：

- **`*_after` 快照来源**：`ensures` 中的 `*_after` 由编译器从 `effects` 声明的写操作**参数合成**——写操作的最终参数即该字段的 after 值（例如 `db.Sku.set_available(available_qty: next_qty)` ⇒ `sku_after.available_qty == next_qty`）。引用了没有写操作支撑的 after 值将报 `E405`。
- **检查时机分层**：静态可判定的是单值精炼类型（常量字面量）、`effects` 白名单、状态跃迁合法性、事务结构与幂等结构；依赖运行时数据的跨对象不变量（`checks`、含 `*_before`/`*_after` 比较的 `ensures`）在运行期断言，并由 Spec-to-Test 生成用例覆盖。

- [ ] **Step 4: 补齐 `../design/positioning.md` 的类型信息**

把该文件中的表格替换为（新增一列「类型」，并把 `type` 定位为语言核心构造）：

|       |      |          |                       |                  |       |
| ----- | ---- | -------- | --------------------- | ---------------- | ------ |
| **衡** | Heng | 权衡、衡器、平衡 | 强类型数值边界、契约不变量、账务/库存平衡 | **最推荐**，短、稳、国际可读 | 通用编程语言 |

并在表格下方追加：

**核心构造**：`type`（领域与精炼类型）、`state`（状态机与合法跃迁）、`function`（纯计算）、`rule`（业务规则：intent / idempotency / context / contract / effects / impl）、`transaction`（原子执行与回滚）。

**目标**：适合 AI 开发的编程语言；人与 AI 共同编写 `.heng` 源码，编译为原生可执行程序。

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test spec_sync`
Expected: PASS。

- [ ] **Step 6: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: fmt 无差异、clippy 无警告、全部测试通过。

- [ ] **Step 7: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "docs: 同步规范诊断码表与 after 快照语义"
```

---

## 后续计划（本计划不覆盖，按序推进）

| 计划 | 覆盖里程碑 | 内容概要 |
|---|---|---|
| 计划 2 | M2 | HIR 定稿 + Rust 后端 codegen + 运行时（事务/乐观锁/Outbox）+ 编译出原生二进制；PostgreSQL + SQLite |
| 计划 3 | M3 | Spec-to-Test 生成器（边界用例 + 属性测试）+ 契约覆盖率报告 + 契约失败上下文回喂 AI |
| 计划 4 | M4 | 增量校验（<300ms）+ 双视图输出（`hengc view`）+ LSP 骨架 + `hengc new --template` |

---

## Self-Review

- **规范覆盖**：§1 目标 → Task 11/12；§2 非目标（无 trait/泛型 → Task 10 仅内置类型；无隐式转换 → 本期不做转换检查）；§3.1 内存模型 → Task 3/4 的不可变数据模型（本期无引用类型，AST 不建模引用）；§3.3 类型系统 → Task 10；§3.4 契约语义 → Task 8/9；§3.5 并发事务 → Task 7（并发守卫 W102 在 Task 5，隔离级别留 M2）；§3.6 编译管线 → Task 5（前端）+ 计划 2（后端）；§3.7 AI 闭环（JSON 诊断） → Task 11；§5 里程碑 M0/M1 → 本计划全部任务；§10 D1–D10 → 全部落位。
- **步骤粒度**：每个步骤给出唯一确定的动作与可验证结果；无 TBD。
- **类型一致性**：`ProgramAst`/`RuleDecl` 字段在 Task 3 定义、Task 4 精确化、Task 8/10 依赖其最终形态，跨任务引用一致；`Diagnostic` 字段在 Task 1 定型，后续只读。
- **Review Focus 覆盖**：#1 → Task 2/3 的不 panic 测试 + Task 12 `malformed.heng`；#2 → Task 5/6 断言诊断行号；#3 → Task 5 `empty_source_produces_no_diagnostics`；#4 → Task 11 JSON 稳定性测试；#5 → Task 5/6 各测试断言 `d.rule`。
- **比例**：计划 13 个任务对应约 13 个可独立验收的交付物，与规范 420 行体量相称。
