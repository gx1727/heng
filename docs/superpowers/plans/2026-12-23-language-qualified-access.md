# A 阶段第三刀：`import … as` 别名与限定访问 实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 加 `import models as m;`（命名空间式导入）与限定访问 `m.Qty` / `m.OrderStatus.Placed` / `m.Doubled(x)` / 路由 `-> m.PlaceOrder`，并让编译器内部归一化成裸名。

**Architecture:** AST 保留限定名（模块检查要看前缀）；**在 HIR 与 facts 边界归一化**（剥前缀），下游检查与 codegen 零改动。模块检查 `checks/modules.rs` 增加 `RefSite.qualifier` 与 `E806_UNKNOWN_QUALIFIER`。

**Tech Stack:** Rust 1.98 / edition 2021；`hengc` 依赖不变；生成项目仅 std。

**Spec:** `docs/superpowers/specs/2026-12-23-language-qualified-access-design.md`（已批准）

---

## Global Constraints

- 生成项目零外部依赖；`hengc` 不新增依赖。
- 诊断码唯一真源 `diagnostic.rs` 的 `codes`；新增 `E806_UNKNOWN_QUALIFIER` 后 `ALL_CODES` 从 36 → **37**，同步长度断言与 `docs/design/spec-v0.1.md` 诊断表。
- 既有 `E101`/`E201`/`E5xx`/`E601`–`E704`/`E801`–`E805`/`W110`/`W120` 语义不改（`E805` 文案扩展为覆盖"别名冲突"，`E806` 是新码）。
- 语义：`import models;` → 未限定 + 限定（`models.X`）都可用；`import models as m;` → **只**允许限定 `m.X`（不引入未限定名）。
- **边界约定**：AST 层看限定名（`checks/modules.rs`）；HIR / facts 层看裸名（其它检查 + codegen）。归一化只在 HIR / facts 构建处做。
- 每个任务结束：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿后提交（中文提交信息）。

---

## Review Focus

1. **`read_type_text` / `parse_type_ref` 不认点** → `m.Qty` / `Option<m.Qty>` / `Id<m.Sku>` 会被读断成残类型。→ Task 1 解析测试覆盖顶层与泛型实参内的限定名。
2. **归一化漏承载处**（`let x: m.Qty` 注解、service 绑定类型、契约文本里的 `m.OrderStatus.Placed`、facts 里的字段/参数类型）→ 生成非法 Rust / 检查误报 E503。→ Task 2 归一化单测 + Task 4 e2e。
3. **限定前缀与普通字段访问混淆**：`sku.available_qty` 是字段访问，不是 `sku` 前缀。只有前缀 ∈ 限定集合（本文件 import 的模块名 ∪ 别名）才当限定引用。→ Task 3 测试。
4. **`as` 导入不引入未限定名**：`import models as m;` 后写 `Sku` 必须报 `E803`。→ Task 3 测试。
5. **别名冲突**：两个 `import … as x;`、或别名等于另一模块名 → `E805`；别名与模块名同指一个模块（`import models; import models as m;`）也应报 `E805`（同一模块两种绑定）。→ Task 3 测试。

---

## 文件结构总览

| 文件 | 责任 |
|---|---|
| `crates/hengc/src/ast.rs`（改） | `ImportDecl.alias: Option<String>` |
| `crates/hengc/src/parser.rs`（改） | `import X as Y;`；类型文本支持点（`read_type_text` / `parse_type_ref`）；route rule 名支持 `m.Rule` |
| `crates/hengc/src/normalize.rs`（新） | `strip_type_qualifiers` / `strip_expr_qualifiers` / `strip_expr_qualifier` |
| `crates/hengc/src/hir.rs`（改） | `build_hir` 归一化类型串、契约文本、impl 体 |
| `crates/hengc/src/facts.rs`（改） | `facts_of` 归一化类型串与 requires 文本 |
| `crates/hengc/src/analysis/mod.rs`（改） | `rule_param_intervals` 读 AST 类型串时剥限定（`contract` 命令） |
| `crates/hengc/src/checks/modules.rs`（改） | 限定引用收集与判定、`E806`、别名冲突 `E805`、W120 认限定 |
| `crates/hengc/src/diagnostic.rs`（改） | `E806_UNKNOWN_QUALIFIER` + `ALL_CODES` 37 |
| `docs/design/spec-v0.1.md`（改） | 诊断表 + E806 行 |
| `demo/orders/src/service.heng`（改） | 改用 `import models as m;` / `import rules as r;` 做 dogfood |
| `crates/hengc/tests/module_parse.rs`、`module_check.rs`（追加）、`module_build.rs`（新） | 各任务测试 |
| `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`（改） | 文档 |

---

### Task 1: `import … as` 语法 + 限定名解析（AST / parser）

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`
- Test: `crates/hengc/tests/module_parse.rs`（追加用例）

**Interfaces:**
- Consumes: 无
- Produces:
  ```rust
  // ast.rs
  #[derive(Debug, Clone)]
  pub struct ImportDecl { pub name: String, pub alias: Option<String>, pub line: usize }
  ```
  parser 行为：
  - `import <模块> [as <别名>];` → `ImportDecl { name, alias }`（`as` 后读一个 Ident）。
  - `read_type_text`：顶层与泛型实参内都允许 `ident . ident`（`m.Qty`、`Option<m.Qty>`、`Id<m.Sku>`、`Result<m.A, m.B>`），类型文本里保留点（`"m.Qty"`）。
  - `parse_type_ref`（service 绑定的类型）同样支持 `m.Qty`。
  - `parse_route_decl` 的 `-> <Rule>` 支持 `m.Rule`（原样存进 `RouteDecl.rule`）。

- [ ] **Step 1: 写失败测试**（追加到 `crates/hengc/tests/module_parse.rs`）：

```rust
#[test]
fn parses_import_alias() {
    let a = ast("import models as m;\ntype Q = Int;\n");
    assert_eq!(a.imports.len(), 1);
    assert_eq!(a.imports[0].name, "models");
    assert_eq!(a.imports[0].alias.as_deref(), Some("m"));
    let b = ast("import models;\n");
    assert_eq!(b.imports[0].alias, None);
}

#[test]
fn qualified_type_text_is_kept_whole() {
    let a = ast(
        r#"
        pub type Money = Int;
        pub schema { Sku { id: Int; } }
        function F(q: m.Qty, r: Option<m.Qty>): Result<m.Money, m.Err> {
          impl { let x: m.Qty = q; return Ok(x); }
        }
        "#,
    );
    let f = &a.functions[0];
    assert_eq!(f.params[0].ty, "m.Qty");
    assert_eq!(f.params[1].ty, "Option<m.Qty>");
    assert_eq!(f.return_type.as_deref(), Some("Result<m.Money, m.Err>"));
}

#[test]
fn qualified_type_in_id_and_service_binding() {
    let a = ast(
        "type SkuId = Id<m.Sku>;\nservice S { route GET /x -> m.Rule { path id: m.SkuId; } }",
    );
    assert_eq!(a.types.len(), 1);
    let b = a.services[0].routes[0].bindings[0].clone();
    assert_eq!(b.ty, "m.SkuId");
}

#[test]
fn qualified_route_rule_is_kept() {
    let a = ast("service S { route GET /x -> m.Rule; }");
    assert_eq!(a.services[0].routes[0].rule, "m.Rule");
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test module_parse`
Expected: FAIL —— `ImportDecl` 无 `alias` 字段；限定类型解析断在点处。

- [ ] **Step 3: 实现**

`ast.rs` 加 `alias`（`ImportDecl` 构造点补 `alias: None` 再在 import 分支里填）。
`parser.rs`：
- import 分支：读完模块名后若 `at_ident("as")` → bump，`expect_ident` 取别名；
- 私有辅助 `fn read_qualified_ident(&mut self) -> Option<String>`：读 Ident，随后 `while peek == Dot && peek_at(1) 是 Ident { bump; bump; push '.'; push ident }`；
- `read_type_text` 顶层与泛型实参内都用该辅助拼文本；
- `parse_type_ref` 里 Ident 之后同样允许点链（`m.SkuId`、`m.Sku` 在 `Id<...>` 里通过泛型实参路径读取）；
- `parse_route_decl` 的 `->` 之后用 `read_qualified_ident`。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test module_parse`
Expected: PASS（原 4 例 + 新 4 例 = 8 例）。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/ast.rs crates/hengc/src/parser.rs crates/hengc/tests/module_parse.rs
git commit -m "feat: 新增 import ... as 语法与限定名的解析"
```

---

### Task 2: 归一化（HIR / facts 边界剥掉限定前缀）

**Files:**
- Create: `crates/hengc/src/normalize.rs`
- Modify: `crates/hengc/src/lib.rs`（`pub mod normalize;`）
- Modify: `crates/hengc/src/hir.rs`（`build_hir` 归一化）
- Modify: `crates/hengc/src/facts.rs`（`facts_of` 归一化）
- Modify: `crates/hengc/src/analysis/mod.rs`（`rule_param_intervals` 剥限定）
- Test: `crates/hengc/src/normalize.rs` 内 `#[cfg(test)]` + `crates/hengc/tests/module_parse.rs` 之外新建 `crates/hengc/tests/qualified_normalize.rs`

**Interfaces:**
- Consumes: Task 1 的 `ImportDecl.alias` 与限定类型文本
- Produces:
  ```rust
  // normalize.rs
  /// 本文件的限定集合：import 的模块名 ∪ `as` 别名。
  pub fn qualifiers_of(ast: &crate::ast::ProgramAst) -> std::collections::HashSet<String>;
  /// 剥掉类型文本（或契约文本）里的限定前缀：`m.Qty` → `Qty`、`Option<m.Qty>` → `Option<Qty>`。
  pub fn strip_type_qualifiers(text: &str, qualifiers: &std::collections::HashSet<String>) -> String;
  /// 剥掉表达式里的限定：`m.OrderStatus.Placed` → `Path{["OrderStatus","Placed"]}`；
  /// `m.Doubled(x)` → `Call{callee: Ident("Doubled")}`；`m.X` → `Ident("X")`。
  pub fn strip_expr_qualifier(expr: &mut crate::expr::Expr, qualifiers: &std::collections::HashSet<String>);
  /// 对语句序列做上述变换（递归进循环/事务/match 分支等）。
  pub fn strip_expr_qualifiers(stmts: &mut Vec<crate::expr::Stmt>, qualifiers: &std::collections::HashSet<String>);
  ```
  归一化规则（写死）：
  - `strip_type_qualifiers`：字符扫描；遇到标识符 `q` 且紧接 `.` 且 `q ∈ qualifiers` → 丢掉 `q.`；否则原样输出。（因此 `Option<m.Qty>` → `Option<Qty>`，`Id<m.Sku>` → `Id<Sku>`，`m.OrderStatus.Placed` 作为契约文本 → `OrderStatus.Placed`。）
  - 表达式：
    - `Field` 链以 `Ident(q)`（q ∈ qualifiers）为根 → 变成 `Path { segments: 剩余各段 }`（单段 → `Ident(seg)`）；
    - `MethodCall { receiver: Ident(q), method, args }`（q ∈ qualifiers，且 q 不是 `db`/`outbox`）→ `Call { callee: Ident(method), args }`（`m.Doubled(x)` 的解析形态就是 MethodCall）；
    - 其余递归（`Call` 的 callee/args、`Binary`、`If`、`Match`、`Block`、`Or`、`Range`、`Unary`、`Field` 的 base 等），并贯穿所有 `Stmt` 变体（`Let` init、`Expr`、`Return`、`Raise`、`Assign`、`Transaction` 体与 `on_abort`、`While` cond/body、`For` iter/body）。

  `hir::build_hir` 接入：`build_hir(ast)` 开头 `let qualifiers = qualifiers_of(ast);` 并对**副本**做归一化——归一化的承载处：
  - `types`：`Alias.target`、`Id.entity`（`TypeDecl` 里 `Id{entity}` 的文本可能是 `m.Sku` → `strip_type_qualifiers`）；
  - `schema` 字段 `ty`；
  - `rule`：`params[].ty`、`return_type`、`contract.requires[].text`、`contract.checks[]`、`contract.ensures[].text`、`impl_body`；
  - `function`：`params[].ty`、`return_type`、contract 文本、`impl_body`；
  - `service`：`routes[].rule`（`m.PlaceOrder` → `PlaceOrder`）、`bindings[].ty`。
  （HIR 构造后直接对 `HirProgram` 里的字符串做 strip + 对 `body` 做 `strip_expr_qualifiers` 是等价做法，二选一，实现者选简单的。）

  `facts::facts_of` 接入：`TypeFactKind::{Alias.target, Id.entity}`、`FieldFact.ty`、`ParamFact.ty`、`RuleFact.requires` 的文本都过一遍 `strip_type_qualifiers`（用 `qualifiers_of(ast)`）。

  `analysis::rule_param_intervals(rule, ast)`：读 AST 参数类型时剥限定（用 `qualifiers_of(ast)`；或把 `types` 的解析统一走剥限定后的文本）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/qualified_normalize.rs`：

```rust
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::normalize::{strip_expr_qualifier, strip_type_qualifiers};
use hengc::parser::Parser;
use std::collections::HashSet;

fn qs(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn strips_type_qualifiers_recursively() {
    let q = qs(&["m"]);
    assert_eq!(strip_type_qualifiers("m.Qty", &q), "Qty");
    assert_eq!(strip_type_qualifiers("Option<m.Qty>", &q), "Option<Qty>");
    assert_eq!(strip_type_qualifiers("Id<m.Sku>", &q), "Id<Sku>");
    assert_eq!(
        strip_type_qualifiers("Result<m.Money, m.Err>", &q),
        "Result<Money, Err>"
    );
    assert_eq!(strip_type_qualifiers("Other.Qty", &q), "Other.Qty");
    assert_eq!(strip_type_qualifiers("Qty", &q), "Qty");
}

#[test]
fn strips_qualified_path_and_call_in_expr() {
    let q = qs(&["m"]);
    let src = "m.OrderStatus.Placed";
    let tokens = Lexer::new(src).tokenize();
    let mut p = Parser::new(tokens);
    let mut e = p.parse_expr().unwrap();
    strip_expr_qualifier(&mut e, &q);
    // `m.OrderStatus.Placed` 归一化成 `OrderStatus.Placed` 的 Rust 路径
    let ctx_hir = hir("");
    let ctx = hengc::codegen::CodegenCtx {
        hir: &ctx_hir,
        rule_name: "R".to_string(),
        param_types: std::collections::HashMap::new(),
        error_type: String::new(),
        option_bindings: std::collections::HashSet::new(),
        function_names: std::collections::HashSet::new(),
    };
    assert_eq!(hengc::codegen::gen_expr(&ctx, &e), "OrderStatus::Placed");
}

#[test]
fn strips_qualified_call_in_expr() {
    let q = qs(&["m"]);
    let tokens = Lexer::new("m.Doubled(3)").tokenize();
    let mut p = Parser::new(tokens);
    let mut e = p.parse_expr().unwrap();
    strip_expr_qualifier(&mut e, &q);
    let ctx_hir = hir("");
    let names: std::collections::HashSet<String> = ["Doubled"].iter().map(|s| s.to_string()).collect();
    let ctx = hengc::codegen::CodegenCtx {
        hir: &ctx_hir,
        rule_name: "R".to_string(),
        param_types: std::collections::HashMap::new(),
        error_type: String::new(),
        option_bindings: std::collections::HashSet::new(),
        function_names: names,
    };
    assert_eq!(hengc::codegen::gen_expr(&ctx, &e), "doubled(3)");
}

#[test]
fn hir_is_normalized_but_ast_keeps_qualifiers() {
    let src = r#"
        import models as m;
        pub function Price(q: m.Qty): Result<m.Money, m.Err> {
          impl { let x = m.Doubled(q); return Ok(x); }
        }
        pub rule R(q: m.Qty): Result<m.Money, m.Err> { impl { return Ok(q); } }
    "#;
    let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
    assert_eq!(ast.functions[0].params[0].ty, "m.Qty"); // AST 保留限定
    let h = build_hir(&ast);
    assert_eq!(h.functions[0].params[0].ty, "Qty"); // HIR 是裸名
    assert_eq!(
        h.functions[0].return_type.as_deref(),
        Some("Result<Money, Err>")
    );
    let h2 = build_hir(
        &Parser::new(Lexer::new(
            "import models as m;\nschema { Sku { id: m.SkuId; } }\ntype SkuId = Id<m.Sku>;",
        )
        .tokenize())
        .parse_program(),
    );
    assert_eq!(h2.schemas[0].fields[0].ty, "SkuId");
}

#[test]
fn facts_are_normalized() {
    let ast = Parser::new(
        Lexer::new("import models as m;\ntype SkuId = Id<m.Sku>;\nrule R(q: m.Qty) { impl @ai {} }")
            .tokenize(),
    )
    .parse_program();
    let facts = hengc::facts::facts_of(&ast);
    assert_eq!(facts.rules[0].params[0].ty, "Qty");
    assert!(matches!(
        &facts.types[0].kind,
        hengc::facts::TypeFactKind::Id { entity } if entity == "Sku"
    ));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test qualified_normalize`
Expected: FAIL —— `normalize` 模块不存在。

- [ ] **Step 3: 实现 `normalize.rs` 并接入 `build_hir` / `facts_of` / `analysis`**

按上面的 Interfaces 实现（含 `#[cfg(test)]` 单测覆盖 `strip_type_qualifiers` 与限定路径/调用的变换）。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test qualified_normalize`
Expected: PASS，5 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/normalize.rs crates/hengc/src/lib.rs crates/hengc/src/hir.rs crates/hengc/src/facts.rs crates/hengc/src/analysis/mod.rs crates/hengc/tests/qualified_normalize.rs
git commit -m "feat: HIR/facts 边界归一化限定名；新增 normalize 模块"
```

---

### Task 3: 模块检查适配限定引用（`E806`、别名冲突、W120）

**Files:**
- Modify: `crates/hengc/src/checks/modules.rs`
- Modify: `crates/hengc/src/diagnostic.rs`（`E806_UNKNOWN_QUALIFIER` + `ALL_CODES` 37）
- Modify: `docs/design/spec-v0.1.md`（诊断表 + E806 行）
- Test: `crates/hengc/tests/module_check.rs`（追加用例）

**Interfaces:**
- Consumes: Task 1 的 `ImportDecl.alias`、Task 2 无关（本检查跑在 AST 上，**不归一化**）
- Produces:
  ```rust
  // checks/modules.rs（内部）
  struct RefSite { qualifier: Option<String>, name: String, line: usize }
  ```
  判定规则（写死）：
  - 别名集合 = `ast.imports` 里每个 import 的 `name` 与 `alias`（`Some` 时）；`prefix → module` 映射：`name → name`、`alias → name`。
  - 限定引用 `q.X`：
    - `q` 不在映射里 → `E806_UNKNOWN_QUALIFIER`；
    - `q` 映射到模块 `M`，`X` 是 `M` 的声明且**非 pub** → `E802_PRIVATE_ACCESS`；
    - `X` 是 `M` 的 pub 声明 → 合法（计入 W120 的"用过"）。
    - 限定引用**不**触发 `E803` / `E804`。
  - 未限定引用 `X`：
    - 只有 `import M;`（`alias == None`）的模块提供未限定名；`import M as m;` **不**提供 → 未限定引用 `M.X` 的导出名时仍报 `E803`（文案提示可写 `m.X` 或改 `import M;`）。
    - 其余沿用上一刀逻辑（`E802` 非 pub、`E803` 漏 import、`E804` 多模块/本地冲突）。
  - `E805` 扩展：① 两个 import 的别名相同；② 别名与某 import 的模块名相同；③ 同一模块被 import 两次（原有）。文案统一为"import 绑定冲突"。
  - 引用收集新增带限定的形态：
    - 类型文本：解析 `ident.ident`（点保留在文本里）→ qualifier=Some(ident) name=ident（递归进 `<...>`）；类型文本里不带点的走未限定。
    - 表达式：`Field { base: Ident(q), name: X }` 且 `q ∈ 别名集合` → 限定引用 `(q, X)`；`Field{base: Field{base: Ident(q), name: A}, name: B}` → 限定引用 `(q, A)`（A 是类型名）；`MethodCall { receiver: Ident(q), method: F, .. }` 且 `q ∈ 别名集合` → 限定引用 `(q, F)`；
    - service 路由 `rule: "m.Rule"` 拆成限定引用 `(m, Rule)`；绑定类型同样走类型文本解析。

- [ ] **Step 1: 写失败测试**（追加到 `crates/hengc/tests/module_check.rs`）：

```rust
#[test]
fn alias_import_qualified_access_is_clean() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1); pub enum E { A; } pub function D(q: Qty): Qty { impl { return q; } }"),
        unit(
            "rules",
            "import models as m;\nrule R(q: m.Qty): Result<m.Qty, m.E> { impl { let x = m.D(q); return Ok(x); } }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn alias_import_does_not_bring_unqualified_names() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models as m;\nrule R(q: Qty) { impl @ai { let x = m.Qty; return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E803_MISSING_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn unknown_qualifier_is_e806() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit(
            "rules",
            "rule R(q: z.Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E806_UNKNOWN_QUALIFIER".to_string()), "{:?}", c);
}

#[test]
fn qualified_private_is_e802() {
    let c = codes(&[
        unit("models", "type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models as m;\nrule R(q: m.Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn qualified_access_disambiguates_two_modules() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit("b", "pub type Qty = Int;"),
        unit(
            "use",
            "import a as ma;\nimport b as mb;\nrule R(q: ma.Qty, r: mb.Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn alias_conflict_is_e805() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit("b", "pub type Other = Int;"),
        unit(
            "use",
            "import a as x;\nimport b as x;\nrule R() { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E805_DUPLICATE_MODULE".to_string()), "{:?}", c);
}

#[test]
fn alias_used_in_service_route_is_clean() {
    let c = codes(&[
        unit(
            "rules",
            "pub rule R(): Result<Int, E> { impl @ai { return Ok(1); } }",
        ),
        unit("svc", "import rules as r;\nservice S { route GET /a -> r.R; }"),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn qualified_usage_counts_for_w120() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit("rules", "import models as m;\nrule R(q: m.Qty) { impl @ai {} }"),
    ]);
    assert!(!c.contains(&"W120_UNUSED_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn field_access_prefix_is_not_a_qualifier() {
    // `sku.available_qty` 不是限定引用（sku 不在别名集合、后段小写）
    let c = codes(&[unit(
        "m",
        "type SkuId = Id<Sku>;\nschema { Sku { id: SkuId; available_qty: Int; } }\nrule R(s: Sku): Result<Int, E> { impl { let q = s.available_qty; return Ok(q); } }",
    )]);
    assert!(c.is_empty(), "{:?}", c);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test module_check`
Expected: FAIL —— 新用例失败（`E806` 常量不存在 → 编译错）。

- [ ] **Step 3: 实现**

按上面的 Interfaces 改 `checks/modules.rs`（新增 `qualifier` 字段、别名映射、`E806`、`E805` 扩展、限定引用收集、W120 更新）；`diagnostic.rs` 加 `E806_UNKNOWN_QUALIFIER`、`ALL_CODES` 37 + 长度断言；`spec-v0.1.md` 诊断表加一行（`E806` 文案：`q.X` 的前缀不是本文件 import 的模块名或别名）。
注意：`tests/module_check.rs` 里 `unit()` 辅助函数从 `ast.imports` 取 `name`（`imports: Vec<String>`）——`ModuleUnit.imports` 字段保持 `Vec<String>`（模块名），别名信息由 `check_modules` 直接读 `unit.ast.imports`。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test module_check` → PASS（原 17 例 + 新 9 例 = 26 例）。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/checks/modules.rs crates/hengc/src/diagnostic.rs crates/hengc/tests/module_check.rs docs/design/spec-v0.1.md
git commit -m "feat: 模块检查适配限定访问（E806、别名冲突、W120）"
```

---

### Task 4: dogfood + e2e + 文档

**Files:**
- Modify: `demo/orders/src/service.heng`（`import models as m;` + `import rules as r;`，绑定类型写 `m.OrderId` 等，路由写 `-> r.PlaceOrder`）
- Create: `crates/hengc/tests/module_build.rs`
- Modify: `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`
- Modify: `docs/superpowers/specs/2026-12-23-language-qualified-access-design.md`（追加「实施结果」）

**Interfaces:**
- Consumes: Task 1–3 的全部交付
- Produces: dogfood 与端到端验证 + 文档同步

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/module_build.rs`：

```rust
use std::path::Path;
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn qualified_imports_build_and_run() {
    let dir = std::env::temp_dir().join("hengc-module-build");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"modbuild\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/models.heng\", \"src/rules.heng\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/models.heng"),
        r#"
        pub type Qty = Int(min: 1);
        pub enum E { Bad; }
        pub state St { A; B; transitions { A -> B; } }
        pub function Doubled(q: Qty): Qty { impl { return q * 2; } }
        "#,
    )
    .unwrap();
    std::fs::write(
        dir.join("src/rules.heng"),
        r#"
        import models as m;
        rule R(q: m.Qty): Result<m.Qty, m.E> {
          impl {
            let d = m.Doubled(q);
            return Ok(d);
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
    let run = Command::new(dir.join("out/target/debug/modbuild"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    // 默认参数 q = 1 → Doubled(1) = 2
    assert!(stdout.contains("rule R => Ok(2)"), "{}", stdout);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test module_build`
Expected: FAIL —— 先确认是「生成代码里出现 `m::doubled` 之类未归一化/编译失败」或闸门报错，而不是测试源码笔误。

- [ ] **Step 3: 跑通测试（若失败是归一化漏点，按 systematic-debugging 修 `normalize`/HIR 接入）**

Run: `cargo test -p hengc --test module_build` → PASS。

- [ ] **Step 4: `demo/orders/src/service.heng` 升级**

```heng
// 订单服务的 HTTP 声明：路由 ↔ rule 一一对应。

import models as m;
import rules as r;

service Orders {
  route POST /orders/{order_id}/items -> r.PlaceOrder as OrderStatus {
    path order_id: m.OrderId;
    body sku_id: m.SkuId;
    body qty: m.Quantity;
    error OutOfStock -> 409;
    error NotFound -> 404;
    error AlreadyCancelled -> 409;
  }
  route GET /orders/{order_id} -> r.GetOrder as OrderStatus {
    path order_id: m.OrderId;
    error NotFound -> 404;
  }
  route POST /orders/{order_id}/cancel -> r.CancelOrder as OrderStatus {
    path order_id: m.OrderId;
    error NotFound -> 404;
    error AlreadyCancelled -> 409;
  }
}
```

跑：`cargo run -q -p hengc -- check --project demo/orders/heng.toml` → 期望零诊断。
（注意：`as OrderStatus` 是响应类型名，纯展示用途；若它也被当引用检查，写成 `as m.OrderStatus`。）

- [ ] **Step 5: 文档**

- `docs/guide.md` 3.8 节：补 `import <模块> as <别名>;` 与限定访问（类型 `/ 表达式 / 路由`），语义表（`import M;` 未限定+限定；`import M as m;` 只限定），`E806` 一行，限制节去掉「没有 `as` 别名 / 限定访问」。
- 诊断码表补 `E806_UNKNOWN_QUALIFIER`；`E805` 文案扩成 import 绑定冲突。
- `README.md` / `README.en.md` 能力行补 `as` 别名与限定访问。
- `CHANGELOG.md` `[Unreleased]` Added 补一段。
- 设计文档追加「实施结果」。

- [ ] **Step 6: 验证 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash demo/run.sh
git add demo/orders crates/hengc/tests/module_build.rs docs README.md README.en.md CHANGELOG.md
git commit -m "feat: 限定访问端到端与 demo dogfood；文档同步 A 阶段第三刀"
```

---

## 收尾

- `cargo test --workspace` 全绿、`bash demo/run.sh` 跑通。
- 删除本计划的 SDD 工作区目录。
- 汇报：裁决清单、Deferred minors、下一步选项。
