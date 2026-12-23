# 实施计划：泛型第一刀（`function` 类型参数 + 内建约束）

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `function Max<T: Numeric>(a: T, b: T): T { … }` 可用：解析 → 检查（`E901`/`E902` + `E503`）→ 生成 Rust 泛型函数（约束映射到 `runtime.rs` 的两个 trait）→ 端到端能跑。

**Architecture:** AST/parser 加类型参数列表；`HirFunction.type_params`；`HirTypeKind::TypeParam` 登记进 `hir.types`（只在 HIR，不进 facts）让 `rust_type_name(hir, "T")` 返回 `"T"`；`generate_function` 输出 `<T: crate::runtime::Numeric, …>`；`runtime.rs` 加 `Numeric` / `Comparable` trait + blanket impl；`checks/function.rs::check_function_program` 加约束名/重名/未声明类型检查。

**Tech Stack:** Rust 1.98 / edition 2021；无新依赖；生成项目仅 std。

**Spec:** `docs/superpowers/specs/2026-12-23-language-generics-design.md`（已批准）

---

## Global Constraints

- 生成项目零外部依赖；`hengc` 不新增依赖。
- 诊断码唯一真源 `diagnostic.rs::codes`；新增 `E901_UNKNOWN_CONSTRAINT`、`E902_DUPLICATE_TYPE_PARAM` 后 `ALL_CODES` 37 → **39**，同步长度断言与 `docs/design/spec-v0.1.md`（`spec_sync` 锁定）。
- **只把类型参数登记进 `HirProgram.types`（`HirTypeKind::TypeParam`），不进 `facts`**（`facts_of` 由 AST 抽，本来就不含）；因此既有 `E501`/`E502`/`E503`（facts 路径）对 rule 里的 `T` 仍报未声明。
- 泛型只支持 `function`；不支持 `rule`/`schema`/`type`/`enum` 泛型；不支持 trait/用户约束；调用处不写类型实参（Rust 推断）。
- 约束只有两个：`Numeric`（算术 + 比较）、`Comparable`（仅比较）；无约束 = 裸 `T`。
- 每个任务结束：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿后提交（中文提交信息）。

---

## Review Focus

1. **`T` 不能被既有 E5xx 放行成已声明类型**：类型参数只进 `hir.types`（codegen 用），不进 `facts`。→ Task 2 测试：`rule R(q: T)` 仍报 `E503`。
2. **`HirTypeKind` 新变体在既有 match 点必须兜底**（`generate_types` 对 TypeParam 输出空；`json_kind_of_rust` / `analysis::type_interval_hir` / `service::bindable_type` 走不 panic 的默认分支）。→ Task 3 单测 + 全量编译。
3. **`parse_rule_like` 重构不能破坏 `rule` 解析**：`function` 的类型参数表在名字与 `(` 之间；`rule` 名字后出现 `<` 不识别为泛型也不 hang。→ Task 1 测试。
4. **模块检查对类型参数名不误报**（类型参数名 `T` 不在全局声明表里 → 忽略）。→ Task 2 测试。
5. **约束不足时由 rustc 报错**（设计已知代价）；`Numeric` 必须覆盖 `+ - * / %` 与比较，否则端到端里 `a > b` 编不过。→ Task 3 trait 定义 + Task 4 e2e。

---

### Task 1: 解析与 AST/HIR（类型参数列表）

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`
- Modify: `crates/hengc/src/hir.rs`
- Test: `crates/hengc/tests/generic_parse.rs`

**Interfaces:**
- Consumes: 无
- Produces:
  ```rust
  // ast.rs
  #[derive(Debug, Clone)]
  pub struct TypeParamDecl { pub name: String, pub constraint: Option<String>, pub line: usize }
  pub struct FunctionDecl { /* 既有字段 */ pub type_params: Vec<TypeParamDecl> }
  // hir.rs
  #[derive(Debug, Clone)]
  pub struct HirTypeParam { pub name: String, pub constraint: Option<String> }
  pub struct HirFunction { /* 既有字段 */ pub type_params: Vec<HirTypeParam> }
  pub enum HirTypeKind { /* 既有 */ TypeParam { name: String } }
  ```
  parser：
  - 把 `parse_rule_like` 拆出 `fn parse_rule_like_named(&mut self, name: String, line: usize) -> Option<RuleDecl>`（名字已读之后的部分：params/return/body）。`parse_rule_decl` = bump + expect_ident + `parse_rule_like_named`；`parse_function_decl` = bump + expect_ident + **解析可选 `<...>` 类型参数** + `parse_rule_like_named`，再转 `FunctionDecl`（`type_params` 带上）。
  - 类型参数列表：`<` 后循环：`Ident [ `:` Ident ]`，逗号分隔，直到 `>`；遇到意外 token 就停止（不 panic、不 hang）。
  - `build_hir`：`HirFunction.type_params` 填上；并把每个类型参数以 `HirType { name, kind: HirTypeKind::TypeParam { name } }` 登记进 `program.types`（在 types 循环之后、schemas 之前 push 或统一在函数循环里 push）。
- [ ] **Step 1: 写失败测试** `crates/hengc/tests/generic_parse.rs`：

```rust
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn parses_single_type_param_with_constraint() {
    let h = hir("function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }");
    assert_eq!(h.functions.len(), 1);
    let tp = &h.functions[0].type_params;
    assert_eq!(tp.len(), 1);
    assert_eq!(tp[0].name, "T");
    assert_eq!(tp[0].constraint.as_deref(), Some("Numeric"));
    assert_eq!(h.functions[0].params.len(), 2);
}

#[test]
fn parses_multiple_type_params_mixed_constraints() {
    let h = hir("function P<A: Comparable, B>(a: A, b: B): B { impl { return b; } }");
    let tp = &h.functions[0].type_params;
    assert_eq!(tp.len(), 2);
    assert_eq!(tp[0].name, "A");
    assert_eq!(tp[0].constraint.as_deref(), Some("Comparable"));
    assert_eq!(tp[1].name, "B");
    assert_eq!(tp[1].constraint, None);
}

#[test]
fn plain_function_has_no_type_params() {
    let h = hir("function F(x: Int): Int { impl { return x; } }");
    assert!(h.functions[0].type_params.is_empty());
}

#[test]
fn rule_name_followed_by_lt_does_not_hang_or_panic() {
    let h = hir("rule R<T>(a: T) { impl @ai {} }\ntype Q = Int;");
    assert_eq!(h.types.len(), 1);
}

#[test]
fn type_params_are_registered_as_type_param_kind() {
    let h = hir("function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }");
    assert!(h
        .types
        .iter()
        .any(|t| t.name == "T" && matches!(t.kind, hengc::hir::HirTypeKind::TypeParam { .. })));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test generic_parse`
Expected: FAIL（编译错误：无 `type_params` / 无 `HirTypeKind::TypeParam`）。

- [ ] **Step 3: 实现 AST / parser / HIR**

按上面的 Interfaces 改 `ast.rs` / `parser.rs` / `hir.rs`；`HirTypeKind::TypeParam` 新变体引入后，编译错误会列出一批需要兜底的 match 点——本任务只做**最小兜底**（`_ => {}`/返回 None/Unsupported 之类，保证编译通过），真正的处理放 Task 3。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test generic_parse` → PASS（5 例）。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/ast.rs crates/hengc/src/parser.rs crates/hengc/src/hir.rs crates/hengc/tests/generic_parse.rs
git commit -m "feat: function 类型参数列表的解析与 HIR 表示"
```

---

### Task 2: 检查（`E901` / `E902` / function 签名的 `E503`）

**Files:**
- Modify: `crates/hengc/src/checks/function.rs`
- Modify: `crates/hengc/src/diagnostic.rs`（2 个新码 + `ALL_CODES` 39）
- Modify: `docs/design/spec-v0.1.md`（诊断表 +2 行）
- Test: `crates/hengc/tests/generic_check.rs`

**Interfaces:**
- Consumes: Task 1 的 `HirFunction.type_params`、`HirTypeKind::TypeParam`
- Produces（都在既有 `check_function_program(hir)` 里追加）：对每个 `hir.functions`：
  - 类型参数约束名 ∈ {`Numeric`, `Comparable`}，否则 `E901_UNKNOWN_CONSTRAINT`（rule 字段 = function 名，line = 该 function 的行）；
  - 同一 function 内类型参数重名 → `E902_DUPLICATE_TYPE_PARAM`；
  - 签名（`params[].ty` 与 `return_type`）里的类型基础名（含泛型实参；丢弃内建词 `Int UInt Decimal Text Bool String Bytes Timestamp Duration Option Result List Map Id`）必须 ∈（`hir.types` 中非 `TypeParam` 的名字 ∪ `hir.schemas` 实体 ∪ `hir.states` ∪ `hir.enums` ∪ 本函数类型参数名），否则 `E503_UNDECLARED_NAME`（rule 字段 = function 名，line = function 行）。
  新增常量：`E901_UNKNOWN_CONSTRAINT`、`E902_DUPLICATE_TYPE_PARAM`；`ALL_CODES` 37 → 39（同步长度断言、spec 诊断表 2 行）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/generic_check.rs`：

```rust
use hengc::checks::function::check_function_program;
use hengc::checks::modules::{check_modules, ModuleUnit};
use hengc::checks::check_ast;
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

fn codes(src: &str) -> Vec<String> {
    check_function_program(&hir(src))
        .into_iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn unknown_constraint_is_e901() {
    let c = codes("function F<T: Nope>(a: T): T { impl { return a; } }");
    assert!(c.contains(&"E901_UNKNOWN_CONSTRAINT".to_string()), "{:?}", c);
}

#[test]
fn duplicate_type_param_is_e902() {
    let c = codes("function F<T, T: Numeric>(a: T): T { impl { return a; } }");
    assert!(c.contains(&"E902_DUPLICATE_TYPE_PARAM".to_string()), "{:?}", c);
}

#[test]
fn unknown_type_in_function_signature_is_e503() {
    let c = codes("function F(a: Missing): Missing { impl { return a; } }");
    assert!(c.contains(&"E503_UNDECLARED_NAME".to_string()), "{:?}", c);
    assert!(c.contains(&"E501_TYPE_MISMATCH".to_string()) || c.contains(&"E503_UNDECLARED_NAME".to_string()), "{:?}", c);
}

#[test]
fn generic_signatures_are_clean() {
    let src = r#"
        type Qty = Int(min: 1);
        function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }
        function OrDefault<T>(o: Option<T>, d: T): T { impl { return d; } }
        function Unwrap<T>(r: Result<T, E>): T { impl { return r; } }
    "#;
    assert!(codes(src).is_empty(), "{:?}", check_function_program(&hir(src)));
}

#[test]
fn type_param_is_not_visible_to_rules() {
    // Review Focus #1：T 只在 function 作用域；rule 里用 T 仍报 E503（facts 路径）
    let src = "function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }\nrule R(q: T) { impl @ai {} }";
    let diags = check_ast(&Parser::new(Lexer::new(src).tokenize()).parse_program());
    assert!(diags.iter().any(|d| d.code == "E503_UNDECLARED_NAME"), "{:?}", diags);
}

#[test]
fn modules_check_ignores_type_params() {
    // Review Focus #4：类型参数名不在全局声明表 → 模块检查忽略
    let ast = Parser::new(Lexer::new("pub function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }").tokenize()).parse_program();
    let unit = ModuleUnit {
        name: "m".to_string(),
        imports: vec![],
        ast,
    };
    let d = check_modules(&[unit]);
    assert!(d.is_empty(), "{:?}", d);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test generic_check`
Expected: FAIL（`E901`/`E902` 常量不存在 → 编译错）。

- [ ] **Step 3: 实现**

在 `checks/function.rs::check_function_program` 里加上述三条校验（类型基础名提取写一个私有 helper：按非标识符切词、丢内建词；`Option<T>` → `T`、`Result<T, E>` → `T`、`E`、`Id<Sku>` → `Sku`）。
`diagnostic.rs`：加 `E901_UNKNOWN_CONSTRAINT`、`E902_DUPLICATE_TYPE_PARAM`，`ALL_CODES` 39，改长度断言。
`docs/design/spec-v0.1.md` 诊断表加 2 行：
- `E901_UNKNOWN_CONSTRAINT` / ERROR / 类型参数的约束名不是 `Numeric` / `Comparable` / 改用内建约束名或去掉约束；
- `E902_DUPLICATE_TYPE_PARAM` / ERROR / 同一条 `function` 的类型参数重名 / 改成不同名字。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test generic_check` → PASS（6 例）。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/checks/function.rs crates/hengc/src/diagnostic.rs crates/hengc/tests/generic_check.rs docs/design/spec-v0.1.md
git commit -m "feat: 泛型约束与签名的静态检查（E901/E902/E503）"
```

---

### Task 3: codegen 与 runtime traits

**Files:**
- Modify: `crates/hengc/src/runtime.rs`（加 `Numeric` / `Comparable` trait + blanket impl）
- Modify: `crates/hengc/src/codegen.rs`（`generate_types` 跳过 `TypeParam`；`generate_function` 输出类型参数列表；`json_kind_of_rust` / `refinement_bounds` 等对 `TypeParam` 兜底）
- Modify: `crates/hengc/src/checks/service.rs` / `crates/hengc/src/analysis/mod.rs`（如 `bindable_type` / `type_interval_hir` 的 match 需要 `TypeParam` 兜底——Task 1 已做最小兜底的话这里确认语义）
- Test: `crates/hengc/src/codegen.rs` 内 `#[cfg(test)]` + `crates/hengc/src/runtime.rs` 内测试

**Interfaces:**
- Consumes: Task 1 的 `HirFunction.type_params` / `HirTypeKind::TypeParam`
- Produces:
  - `runtime.rs`：
    ```rust
    pub trait Numeric:
        PartialEq + PartialOrd + Copy
        + std::ops::Add<Output = Self> + std::ops::Sub<Output = Self>
        + std::ops::Mul<Output = Self> + std::ops::Div<Output = Self> + std::ops::Rem<Output = Self>
    {}
    impl<T> Numeric for T where T: PartialEq + PartialOrd + Copy + std::ops::Add<Output = T> + std::ops::Sub<Output = T> + std::ops::Mul<Output = T> + std::ops::Div<Output = T> + std::ops::Rem<Output = T> {}
    pub trait Comparable: PartialEq + PartialOrd + Copy {}
    impl<T: PartialEq + PartialOrd + Copy> Comparable for T {}
    ```
  - `generate_function` 签名：有类型参数时生成 `pub fn <snake>(<T: crate::runtime::Numeric, U>)(...)`（约束映射：`Numeric` → `crate::runtime::Numeric`，`Comparable` → `crate::runtime::Comparable`，无约束 → 裸 `T`）；无类型参数时保持 `pub fn <snake>(`。
  - `generate_types` 对 `HirTypeKind::TypeParam` 不产出任何东西。

- [ ] **Step 1: 写失败测试**（`codegen.rs` 的 `mod tests` 里加）：

```rust
    #[test]
    fn generates_generic_function_with_constraint() {
        let code = gen_full(
            "function Max<T: Numeric>(a: T, b: T): T { impl { if (a > b) { return a; } return b; } }",
        );
        assert!(
            code.contains("pub fn max<T: crate::runtime::Numeric>(a: T, b: T) -> T"),
            "{}",
            code
        );
    }

    #[test]
    fn generates_unconstrained_generic_with_option() {
        let code = gen_full(
            "function OrDefault<T>(o: Option<T>, d: T): T { impl { return d; } }",
        );
        assert!(code.contains("pub fn or_default<T>(o: Option<T>, d: T) -> T"), "{}", code);
    }

    #[test]
    fn type_param_emits_no_type_item() {
        let code = gen_full("function Max<T: Numeric>(a: T, b: T): T { impl { return a; } }");
        assert!(!code.contains("pub type T"), "{}", code);
        assert!(!code.contains("pub struct T"), "{}", code);
        assert!(!code.contains("pub const T_"), "{}", code);
    }
```

（`gen_full` 是 codegen 测试里既有的"生成 types + functions 拼起来"的辅助——按既有测试写法调它或 `generate_types`+`generate_functions`；若 `gen_full` 里没含 functions，改用 `generate_functions(&hir)` 直接断言。）

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --lib codegen`
Expected: FAIL —— 泛型签名还没生成（`pub fn max(a: T, b: T)` 之类）/ `generate_types` 可能 panic 或产出错误项。

- [ ] **Step 3: 实现**

按上面的 Interfaces 改 `runtime.rs` 与 `codegen.rs`；同时确认 `json_kind_of_rust`、`refinement_bounds`、`service::bindable_type`、`analysis::type_interval_hir` 对 `TypeParam` 都是「不 panic、返回不支持/None」。

- [ ] **Step 4: 跑测试确认通过 + 全量回归**

Run: `cargo test -p hengc --lib codegen` → PASS。
Run: `cargo test --workspace` → 全绿（若某生成测试对 `generate_types` 输出做整体比对且受 TypeParam 影响，按语义修）。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/runtime.rs crates/hengc/src/codegen.rs crates/hengc/src/checks/service.rs crates/hengc/src/analysis/mod.rs crates/hengc/tests
git commit -m "feat: 生成泛型 function 与 runtime Numeric/Comparable 约束"
```

---

### Task 4: 端到端 + 文档

**Files:**
- Create: `crates/hengc/tests/generic_e2e.rs`
- Modify: `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`
- Modify: `docs/superpowers/specs/2026-12-23-language-generics-design.md`（追加「实施结果」）

**Interfaces:**
- Consumes: Task 1–3 的交付
- Produces: 端到端验证 + 文档同步

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/generic_e2e.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn generic_functions_build_and_run() {
    let dir = std::env::temp_dir().join("hengc-generic-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"genrun\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/a.heng"),
        r#"
        type Qty = Int(min: 1);
        enum E { Bad; }
        function Max<T: Numeric>(a: T, b: T): T {
          impl { if (a > b) { return a; } return b; }
        }
        function OrDefault<T>(o: Option<T>, default: T): T {
          impl {
            return match (o) { Some(v) => v, None => default };
          }
        }
        rule Total(q: Qty): Result<Int, E> {
          impl {
            let m = Max(q, 7);
            let n = Max(1, 2);
            let u = OrDefault(Some(m), 0);
            return Ok(u + n);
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
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(dir.join("out/target/debug/genrun"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    // q 默认 1 → Max(1,7)=7；Max(1,2)=2；OrDefault(Some(7),0)=7 → 9
    assert!(stdout.contains("rule Total => Ok(9)"), "{}", stdout);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test generic_e2e`
Expected: FAIL —— 此前 `T` 会退化成 `i64` 或签名生成错误导致编译失败。

- [ ] **Step 3: 跑通测试（若失败是 codegen 漏点，按 systematic-debugging 修）**

Run: `cargo test -p hengc --test generic_e2e` → PASS。

- [ ] **Step 4: 文档**

- `docs/guide.md`：
  - 3.7 `function` 小节追加「泛型与约束」：示例 `Max<T: Numeric>`、`OrDefault<T>`；约束表（`Numeric` / `Comparable` / 无约束）与可用运算符；说明调用处不写类型实参（Rust 推断）、约束不足时报错来自 rustc。
  - 诊断码表补 `E901_UNKNOWN_CONSTRAINT`、`E902_DUPLICATE_TYPE_PARAM` 两行。
  - 限制节：「泛型只支持 `function` 的类型参数 + 内建约束（`Numeric`/`Comparable`）；没有 trait、用户自定义约束、泛型 `rule`/`schema`/`type`、调用处显式类型实参」。
- `README.md` / `README.en.md`：能力行补「`function` 泛型（`<T: Numeric>`）」；路线图加 `M6 语言能力（第五刀）` 行。
- `CHANGELOG.md` `[Unreleased]` Added 补一段。
- 设计文档追加「实施结果」。

- [ ] **Step 5: 验证 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash demo/run.sh
git add crates/hengc/tests/generic_e2e.rs docs README.md README.en.md CHANGELOG.md
git commit -m "feat: 泛型 function 端到端；文档同步泛型第一刀"
```

---

## 收尾

- `cargo test --workspace` 全绿、`bash demo/run.sh` 跑通。
- 删除本计划的 SDD 工作区目录。
- 汇报：裁决、Deferred minors、下一步。
