# A 阶段第二刀：模块与可见性（`import` / `pub`）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `.heng` 文件变成有边界的模块：`pub` 导出、`import` 声明依赖；跨模块引用私有或漏 import 在编译期报错；`demo/orders` 与测试同步升级。

**Architecture:** 前端加两处语法（`pub` 前缀、`import` 语句）；新增独立检查模块 `checks/modules.rs`（在合并视图上做可见性判定，不改既有 `E101`/`E201`/`E5xx` 检查器）；`hengc check` 与 `hengc build` 闸门接入 `E801`–`E805` / `W120`。

**Tech Stack:** Rust 1.98 / edition 2021；`hengc` 依赖不变（serde + serde_json）；生成项目仅 std。

**Spec:** `docs/superpowers/specs/2026-12-23-language-modules-and-visibility-design.md`（已批准；用户已拍板「直接强制」）

---

## Global Constraints

- 生成项目零外部依赖；`hengc` 不新增依赖。
- 诊断码唯一真源 `crates/hengc/src/diagnostic.rs` 的 `codes`；新增 6 个码（E801–E805、W120）后 `ALL_CODES` 从 30 → **36**，同步改长度断言与 `docs/design/spec-v0.1.md` 诊断表（`tests/spec_sync.rs` 锁定两者相等）。
- 不改既有检查器的逻辑（`types.rs` / `state.rs` / `effects.rs` / `transaction.rs` / `contract.rs` / `idempotency.rs` / `requires_class.rs` / `service.rs` / `function.rs`）；本检查是独立模块。
- **不做兼容开关**：多文件项目一律要求 `pub` + `import`。
- **模块名 = 文件名 stem**（`src/models.heng` → `models`）；检查结果与文件顺序无关。
- 模块检查**不**接入 `checks::check_ast` / `check_texts`（LSP 暂不带，和 service/function 检查的现状一致）。
- 快速路径：所有文件文本都不含 `pub` 与 `import` 时，`check_module_files` 直接返回空（不解析）。
- 每个任务结束：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿后提交（中文提交信息）。

---

## Review Focus

1. **`let x: T` 的类型注解必须被收集**：漏了会放行声明在别的模块的非 `pub` 类型。→ Task 2 测试（私有类型只出现在 `let` 注解里也要报 E802）。
2. **局部变量与全局名同名不误报**：解析器约定路径首段大写、局部变量小写；引用收集只比对全局声明表里的名字。→ Task 2 测试（参数名 `qty` 与类型名不冲突，零诊断）。
3. **`pub schema { ... }` 导出块内全部实体**：`Id<Sku>` 与 `db.Sku.*` 的实体名也要查可见性，只看 schema 的 `is_pub` 标记。→ Task 2 测试（未 pub 的实体被别模块 `Id<Sku>` 引用 → E802）。
4. **`service` 块引用别模块的 rule**：`service.heng` 必须 `import rules;` 且 rule 是 `pub`。→ Task 2 测试 + Task 3 的 `demo/orders`。
5. **同 stem 的两个文件**（`a/models.heng` 与 `b/models.heng`）→ `E805`，不能静默取第一个。→ Task 2 测试。

---

## 文件结构总览

| 文件 | 责任 |
|---|---|
| `crates/hengc/src/ast.rs`（改） | `ImportDecl`、`ProgramAst.imports`、6 个声明节点的 `is_pub` |
| `crates/hengc/src/parser.rs`（改） | `pub` 前缀、`import` 语句；`parse_named_decl` 辅助 |
| `crates/hengc/src/checks/modules.rs`（新） | 模块表 + 引用收集 + `E801`–`E805` / `W120` |
| `crates/hengc/src/checks/mod.rs`（改） | `pub mod modules;` |
| `crates/hengc/src/diagnostic.rs`（改） | 6 个新码 + `ALL_CODES` 36 |
| `crates/hengc/src/main.rs`（改） | `run_check` / `run_build` 闸门接入 `check_module_files` |
| `docs/design/spec-v0.1.md`（改） | 诊断表 6 行 |
| `demo/orders/src/*.heng`（改） | `pub` / `import` 升级 |
| `crates/hengc/tests/module_parse.rs`、`module_check.rs`（新） | 各任务测试 |
| `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`（改） | 文档 |

---

### Task 1: `pub` 前缀与 `import` 语句（AST + parser）

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`（以及 `crates/hengc/src/analysis/mod.rs` 里 3 个构造 `TypeDecl` 的测试辅助）
- Test: `crates/hengc/tests/module_parse.rs`

**Interfaces:**
- Consumes: 无
- Produces:
  ```rust
  // ast.rs
  pub struct ProgramAst { /* 既有字段 */ pub imports: Vec<ImportDecl> }
  #[derive(Debug, Clone)]
  pub struct ImportDecl { pub name: String, pub line: usize }
  // 以下 6 个结构体各新增字段 `pub is_pub: bool`（构造默认 false）：
  //   TypeDecl, EnumDecl, StateDecl, SchemaDecl, RuleDecl, FunctionDecl
  ```
  parser 内部：私有辅助 `fn parse_named_decl(&mut self, ast: &mut ProgramAst, kw: &str, is_pub: bool) -> bool`（`type` / `schema` / `enum` / `state` / `rule` / `function` 六种；把 `is_pub` 落到各 decl 上）。`parse_program` 里：
  - 六个关键字分支改为调 `parse_named_decl(ast, kw, false)`；
  - 新分支 `"import"`：`bump` → `expect_ident` → 可选吃掉 `;` → `ast.imports.push(ImportDecl { name, line })`；
  - 新分支 `"pub"`：`bump` → 若下一个是 Ident 则取关键字调 `parse_named_decl(ast, kw, true)`，否则 `skip_to_recovery_point`。
  - `pub service` 不允许（`parse_named_decl` 不认 `service`，回到 `skip_to_recovery_point`）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/module_parse.rs`：

```rust
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn ast(src: &str) -> hengc::ast::ProgramAst {
    Parser::new(Lexer::new(src).tokenize()).parse_program()
}

#[test]
fn parses_pub_prefix_on_all_decl_kinds() {
    let a = ast(
        r#"
        pub type Qty = Int(min: 1);
        pub enum E { A; }
        pub state S { X; Y; transitions { X -> Y; } }
        pub schema { Sku { id: Int; } }
        pub rule R(): Result<Int, E> { impl { return Ok(1); } }
        pub function F(): Int { impl { return 1; } }
        "#,
    );
    assert!(a.types[0].is_pub);
    assert!(a.enums[0].is_pub);
    assert!(a.states[0].is_pub);
    assert!(a.schemas[0].is_pub);
    assert!(a.rules[0].is_pub);
    assert!(a.functions[0].is_pub);
}

#[test]
fn declarations_are_private_by_default() {
    let a = ast("type Qty = Int(min: 1);\nenum E { A; }\n");
    assert!(!a.types[0].is_pub);
    assert!(!a.enums[0].is_pub);
}

#[test]
fn parses_import_statements() {
    let a = ast("import models;\nimport rules;\ntype Qty = Int(min: 1);\n");
    assert_eq!(a.imports.len(), 2);
    assert_eq!(a.imports[0].name, "models");
    assert_eq!(a.imports[1].name, "rules");
    assert_eq!(a.types.len(), 1);
}

#[test]
fn malformed_import_does_not_hang_or_panic() {
    let a = ast("import ;\ntype Qty = Int;\n");
    assert_eq!(a.types.len(), 1);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test module_parse`
Expected: FAIL —— 编译错误（`ProgramAst` 无 `imports`、类型无 `is_pub`）。

- [ ] **Step 3: 实现 AST 字段与 parser 分支**

按上面的 Interfaces 修改 `ast.rs` 与 `parser.rs`；把 `parser.rs` 里 6 个 decl 构造点补 `is_pub: false`（`parse_named_decl` 里赋成传入的 `is_pub`），`analysis/mod.rs` 里 3 处 `TypeDecl` 测试构造补 `is_pub: false`。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test module_parse`
Expected: PASS，4 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/ast.rs crates/hengc/src/parser.rs crates/hengc/src/analysis/mod.rs crates/hengc/tests/module_parse.rs
git commit -m "feat: 新增 pub 前缀与 import 语句的解析"
```

---

### Task 2: 模块可见性检查（`E801`–`E805`、`W120`）

**Files:**
- Create: `crates/hengc/src/checks/modules.rs`
- Modify: `crates/hengc/src/checks/mod.rs`（`pub mod modules;`）
- Modify: `crates/hengc/src/diagnostic.rs`（6 个码 + `ALL_CODES` 36）
- Modify: `crates/hengc/src/main.rs`（`run_check` 追加、`run_build` 闸门追加）
- Modify: `docs/design/spec-v0.1.md`（诊断表 6 行）
- Test: `crates/hengc/tests/module_check.rs`

**Interfaces:**
- Consumes: Task 1 的 `ProgramAst.imports` / `is_pub`
- Produces:
  ```rust
  // checks/modules.rs
  pub struct ModuleUnit {
      pub name: String,             // 文件 stem
      pub imports: Vec<String>,     // `import x;` 的模块名（按出现顺序）
      pub ast: ProgramAst,
  }
  /// 纯函数：对一组模块做可见性检查（便于单测）。
  pub fn check_modules(units: &[ModuleUnit]) -> Vec<Diagnostic>;
  /// 读一组 `.heng` 文件 → 模块单元 → 检查（无 `pub`/`import` 时快速返回空）。
  pub fn check_module_files(files: &[std::path::PathBuf]) -> Vec<Diagnostic>;
  ```
  新诊断码（常量名与表一致）：

  | 码 | 级别 | 触发条件 | `rule` 字段 / `line` |
  |---|---|---|---|
  | `E801_UNKNOWN_MODULE` | ERROR | `import X;` 找不到模块 X | 导入方模块名 / import 行 |
  | `E802_PRIVATE_ACCESS` | ERROR | 引用了别模块里没有 `pub` 的声明 | 引用方模块名 / 首次引用行 |
  | `E803_MISSING_IMPORT` | ERROR | 引用别模块导出的名字但没 `import` 该模块 | 引用方模块名 / 首次引用行 |
  | `E804_IMPORT_CONFLICT` | ERROR | 两个被 import 的模块导出同名；或 import 的名字与本地声明同名 | 引用方模块名 / 首次引用行 |
  | `E805_DUPLICATE_MODULE` | ERROR | 两个文件 stem 相同；或同一模块被 import 两次 | 导入方模块名 / import 行（同名文件取第二个文件的行 1） |
  | `W120_UNUSED_IMPORT` | WARN | 导入了模块但没用它的任何名字 | 导入方模块名 / import 行 |

  文案要求：中文、祈使句、给可操作建议（如 E803：`补一行 "import models;"`；E802：`给 "Qty" 加 pub，或把它留在本模块内`）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/module_check.rs`：

```rust
use hengc::checks::modules::{check_modules, ModuleUnit};
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn unit(name: &str, src: &str) -> ModuleUnit {
    let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
    ModuleUnit {
        name: name.to_string(),
        imports: ast.imports.iter().map(|i| i.name.clone()).collect(),
        ast,
    }
}

fn codes(units: &[ModuleUnit]) -> Vec<String> {
    check_modules(units)
        .into_iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn missing_import_is_e803() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit("rules", "rule R(q: Qty) { impl @ai { return Ok(q); } }"),
    ]);
    assert!(c.contains(&"E803_MISSING_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn importing_pub_decl_is_clean() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models;\nrule R(q: Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn private_decl_is_e802() {
    let c = codes(&[
        unit("models", "type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models;\nrule R(q: Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn unknown_module_is_e801() {
    let c = codes(&[unit("rules", "import nowhere;\nrule R() { impl @ai {} }")]);
    assert!(c.contains(&"E801_UNKNOWN_MODULE".to_string()), "{:?}", c);
}

#[test]
fn duplicate_module_stem_is_e805() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit("models", "pub type Other = Int;"),
    ]);
    assert!(c.contains(&"E805_DUPLICATE_MODULE".to_string()), "{:?}", c);
}

#[test]
fn importing_same_module_twice_is_e805() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit("rules", "import models;\nimport models;\nrule R() { impl @ai {} }"),
    ]);
    assert!(c.contains(&"E805_DUPLICATE_MODULE".to_string()), "{:?}", c);
}

#[test]
fn two_imported_modules_exporting_same_name_is_e804() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit("b", "pub type Qty = Int;"),
        unit(
            "use",
            "import a;\nimport b;\nrule R(q: Qty) { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E804_IMPORT_CONFLICT".to_string()), "{:?}", c);
}

#[test]
fn imported_name_clashing_with_local_is_e804() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit(
            "use",
            "import a;\ntype Qty = Int;\nrule R(q: Qty) { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E804_IMPORT_CONFLICT".to_string()), "{:?}", c);
}

#[test]
fn unused_import_is_w120() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit("rules", "import models;\nrule R() { impl @ai {} }"),
    ]);
    assert!(c.contains(&"W120_UNUSED_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn private_type_only_used_in_let_annotation_is_e802() {
    // Review Focus #1
    let c = codes(&[
        unit("models", "type Hidden = Int;"),
        unit(
            "use",
            "import models;\nrule R() { impl { let x: Hidden = 1; return Ok(x); } }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn private_schema_entity_in_id_is_e802() {
    // Review Focus #3
    let c = codes(&[
        unit("models", "schema { Sku { id: Int; } }"),
        unit(
            "use",
            "import models;\ntype SkuId = Id<Sku>;",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn service_referencing_rule_needs_import_and_pub() {
    // Review Focus #4
    let c = codes(&[
        unit("rules", "rule R(): Result<Int, E> { impl @ai { return Ok(1); } }"),
        unit(
            "svc",
            "import rules;\nservice S { route GET /a -> R; }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
    let ok = codes(&[
        unit(
            "rules",
            "pub rule R(): Result<Int, E> { impl @ai { return Ok(1); } }",
        ),
        unit("svc", "import rules;\nservice S { route GET /a -> R; }"),
    ]);
    assert!(ok.is_empty(), "{:?}", ok);
}

#[test]
fn local_use_of_private_decl_needs_no_pub() {
    let c = codes(&[unit(
        "m",
        "type Qty = Int(min: 1);\nrule R(q: Qty) { impl @ai { return Ok(q); } }",
    )]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn parameter_named_like_a_type_is_not_a_reference() {
    // Review Focus #2：局部变量（小写）不参与全局名比对
    let c = codes(&[unit(
        "m",
        "pub type Qty = Int(min: 1);\nrule R(qty: Int) { impl @ai { let qty = qty + 1; return Ok(qty); } }",
    )]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn files_without_pub_or_import_skip_fast() {
    let dir = std::env::temp_dir().join("hengc-module-fastpath");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.heng");
    std::fs::write(&p, "type Qty = Int(min: 1);\n").unwrap();
    assert!(hengc::checks::modules::check_module_files(&[p]).is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test module_check`
Expected: FAIL —— `checks::modules` 模块不存在。

- [ ] **Step 3: 实现 `checks/modules.rs`**

要点：
- **模块表**：`name → { decls: HashMap<String, DeclInfo { is_pub: bool, kind: &'static str, line: usize }>, imports, refs }`。
  - 声明收集：`ast.types`（`type`）、`ast.enums`（`enum`）、`ast.states`（`state`）、`ast.schemas`（`schema`，用 `entity` 作名字）、`ast.rules`（`rule`）、`ast.functions`（`function`）。
  - 同 stem 两个文件 → `E805`（后者行 1）。
  - 同一模块重复 `import` → `E805`（第 2 次的行）。
  - `import X` 且 X 不在模块表 → `E801`。
- **引用收集**（每个模块 → `Vec<(name, line)>`，去重保留首次）：
  1. `type` 声明的别名目标 / `Id` 实体；`schema` 字段类型；`state` 字段无类型（跳过）；`rule` / `function` 的参数与返回类型；`impl` 体里的 `Stmt::Let { ty: Some(t) }`。
  2. 类型文本解析：把字符串按非标识符字符切词，递归处理泛型实参，**丢弃内建词** `Int UInt Decimal Text Bool String Bytes Timestamp Duration Option Result List Map Id`（`Id<Sku>` 的 `Sku` 保留）。
  3. 表达式路径首段（`Expr::Path { segments }` → `segments[0]`），遍历所有语句 / 表达式（含 `While`/`For`/`Assign`/`Or` 块/`Match` 分支）。
  4. 单段调用名（`Expr::Call` 的 callee：`Ident` 或单段 `Path`）。
  5. `context` 绑定的 `entity`、`extract::collect_db_calls(&impl_body)` 的 `entity`、`effects` 里 `target` 以 `db.` 开头的实体名。
  6. `service` 路由的 `rule` 名与参数绑定类型（`bindings[].ty`）。
- **判定**（对模块 M 的每个引用 `N`）：
  - `N` 是 M 的本地声明 → 跳过（但若 M 还 import 了别的导出同名模块 → `E804`）。
  - 找到所有声明 `N` 的别模块：
    - 有任一未 `pub` → `E802`；
    - 全部 `pub` 但 M 没 import 其中任何模块（或引用的那个没被 import）→ `E803`；具体：若 M import 了声明 `N` 的模块且该声明 pub → 合法；否则若有未 pub → E802；否则 → E803。
    - M import 了**多个**声明 `N` 的模块（且都 pub）→ `E804`；
    - M 本地也声明 `N` 且 import 的模块导出 `N` → `E804`。
  - 模块表中无 `N` → 跳过（既有检查负责）。
- **W120**：模块 import 了 X（X 存在），但 M 的引用集合里没有任何属于 X 的导出名 → 一条 warn。
- **去重**：同模块 + 同码 + 同名只报一次（`line` 取首次）。
- `check_module_files`：所有文件读完 —— 若全部文本都**不含** `"import"` 且不含 `"pub"` → 返回空（快速路径，不解析）；否则按 stem 构造 `ModuleUnit` 调 `check_modules`。
- `diagnostic.rs`：新增 6 个常量 + `ALL_CODES` 36 + 长度断言；`spec-v0.1.md` 诊断表加 6 行（文案参照设计文档 §4.5 表）。
- `main.rs`：`run_check` 在 `check_function_files` 之后追加 `diags.extend(hengc::checks::modules::check_module_files(&files));`；`run_build` 闸门里 `gate.extend(hengc::checks::modules::check_module_files(paths));`。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test module_check`
Expected: PASS，16 个用例全绿。

- [ ] **Step 5: 全量检查（预期既有测试可能有红，按 Task 3 修）+ 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace   # 记录变红的测试名单，Task 3 处理；若 `hengc check` 相关测试红，说明需要加 pub/import
git add crates/hengc/src/checks/modules.rs crates/hengc/src/checks/mod.rs crates/hengc/src/diagnostic.rs crates/hengc/src/main.rs crates/hengc/tests/module_check.rs docs/design/spec-v0.1.md
git commit -m "feat: 新增模块可见性检查（E801–E805、W120）"
```

> Task 2 的完成契约要求全量套件全绿——若既有测试因新检查变红，**先在本任务内**按 Task 3 的方式补 `pub`/`import` 再提交（Task 3 就变成验收与 demo 升级）。

---

### Task 3: 升级 `demo/orders` 与既有测试

**Files:**
- Modify: `demo/orders/src/models.heng`、`rules.heng`、`service.heng`
- Modify: 因新检查变红的测试（预期：`crates/hengc/tests/function_check.rs` 的跨文件用例、`service_e2e.rs` 依赖的 demo、可能的其他多文件 CLI 测试）

**Interfaces:**
- Consumes: Task 2 的 `check_modules`
- Produces: 全仓绿色 + `demo/run.sh` 跑通

- [ ] **Step 1: 升级 `demo/orders`**

- `models.heng`：`type` / `enum` / `state` / `schema` 前全部加 `pub`。
- `rules.heng`：顶部加 `import models;`；三条 rule 前加 `pub`。
- `service.heng`：顶部加 `import models;` 与 `import rules;`（绑定类型来自 models，路由指向 rules 的 rule）。
- 跑：`cargo run -q -p hengc -- check --project demo/orders/heng.toml` → 期望零诊断。

- [ ] **Step 2: 跑全量测试，逐个修复变红用例**

Run: `cargo test --workspace`
Expected: 变红的用例按语义修：跨文件引用处加 `pub` + `import`；断言"现在会报 E8xx"的测试改成断言新码。
记录最终：`cargo test --workspace` 全绿。

- [ ] **Step 3: 跑 `demo/run.sh`**

Run: `bash demo/run.sh` → exit 0；第 11 步订单服务仍然 `"Placed"`。

- [ ] **Step 4: 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash demo/run.sh
git add demo/orders crates/hengc/tests
git commit -m "feat: demo/orders 与既有测试升级为 pub + import"
```

---

### Task 4: 文档与实施结果

**Files:**
- Modify: `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`
- Modify: `docs/superpowers/specs/2026-12-23-language-modules-and-visibility-design.md`（追加「实施结果」）

**Interfaces:**
- Consumes: Task 1–3 的全部交付
- Produces: 文档与实现一致

- [ ] **Step 1: `docs/guide.md`**

- 「3. 语言速查」新增小节「3.8 模块与可见性」：文件=模块、`pub`、`import`、可见性规则表（本地直接用；跨模块需要 `pub` + `import`）、`demo/orders` 的 `import` 示例。
- 诊断码表补 `E801`–`E805`、`W120` 六行。
- 限制节补：不支持 `as` 别名 / 限定访问 / 选择性导入 / 嵌套 `mod`；模块名 = 文件名 stem。

- [ ] **Step 2: `README.md` / `README.en.md` / `CHANGELOG.md`**

- README 能力列表加「模块与可见性」；路线图 M6 行补 `import` / `pub`。
- README.en 同步。
- CHANGELOG `[Unreleased]` 加 **Breaking** 小节：多文件项目现在要求 `pub` + `import`（`demo/orders` 已升级）；Added 里列 `pub` / `import` / E801–E805 / W120。

- [ ] **Step 3: 设计文档追加「实施结果」**

记录交付内容与执行台账里的裁定（如有偏差）。

- [ ] **Step 4: 验证 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add docs README.md README.en.md CHANGELOG.md
git commit -m "docs: 补充模块与可见性用法，记录 A 阶段第二刀实施结果"
```

---

## 收尾

- `cargo test --workspace` 全绿、`bash demo/run.sh` 跑通。
- 删除本计划的 SDD 工作区目录（git 历史即记录）。
- 汇报：裁决清单、Deferred minors、下一步选项（`as` 别名 / 选择性导入 / 泛型与 trait / 闭包）。
