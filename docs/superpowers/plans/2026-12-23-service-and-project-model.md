# 业务程序落地（B 阶段）实施计划 —— 项目模型 + 声明式服务

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 `hengc build` 产出的程序成为**能应答 HTTP 请求的业务服务**，并引入 `heng.toml` 工程清单与 `.heng` 内的声明式 `service` 块。

**Architecture:** 编译器侧新增三块：① `project.rs`（`heng.toml` 解析 + 工程模型）② `service` 块前端（AST → parser → HIR → `checks/service.rs` 静态检查）③ codegen 生成路由表与 per-route 处理器。运行时侧新增一个**自包含 std-only 模块** `runtime_http.rs`（HTTP/1.1 + JSON），沿用现有 `runtime.rs` 的「既是自己 crate 的模块、又被 `include_str!` 复制进生成项目」套路。生成项目零外部依赖。

**Tech Stack:** Rust 1.98 / edition 2021；编译器 crate `hengc`（依赖仅 serde + serde_json，**不新增依赖**）；生成项目仅 std。

**Spec:** `docs/superpowers/specs/2026-12-23-service-and-project-model-design.md`（已批准；本计划的「与设计文档的偏差」一节记录了两处实现层收敛）

---

## Global Constraints

- 生成项目**零外部依赖**：HTTP 与 JSON 全部手写，仅用 std。**不得**为生成项目引入 axum / serde / tokio。
- `hengc` crate **不新增 crate 依赖**：`heng.toml` 用手写的迷你 TOML 解析器（只支持 `[section]`、`key = value`、字符串/整数/布尔）。
- 诊断码唯一真源是 `crates/hengc/src/diagnostic.rs` 的 `codes` 模块；新增码必须同时加进 `ALL_CODES`（当前 15 个 → 本计划后 26 个），并同步更新 `diagnostic.rs` 里断言 `ALL_CODES.len() == 15` 的那个测试。
- 新诊断码段：**E6xx**（服务与工程模型）与 **W110**。已有 E1xx–E5xx/W1xx 码的语义**不得改动**。
- 诊断文案风格：中文、祈使句、给出可操作建议；`Diagnostic.rule` 字段填相关 rule 名，工程级问题填 `"project"`。
- 用户拍板的四条不可动摇：① `Id<T>` 在 JSON 中**序列化为 string**；② 只跑 `cargo publish --dry-run`，**不真发** crates.io；③ **预留 middleware 钩子**（本阶段不实现鉴权）；④ B 完成后**立刻进入 A 阶段**。
- 现有 CLI 行为**不得回退**：`hengc check <文件>...` 等老用法继续可用（`--project` 与显式文件互斥）。
- 每个任务结束提交一次，提交信息用中文（`feat:` / `fix:` / `test:` / `docs:` 前缀）。
- 每个任务结束必须跑：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（三者全绿才算完成）。

---

## Review Focus

以下五类输入/情形是设计文档没有逐条钉死、但真实用户一定会踩的；每一条都在下方对应任务里有测试钉住：

1. **`Id<T>` 的入参方向**：JSON 里域 ID 是 string（"12"），不是 number——用户按 §5.4 的输出格式写请求体，最容易在这里踩空。→ 转换逻辑在 Task 5，钉住它的用例在 Task 7。
2. **请求体不是合法 JSON / 体是数组而不是对象**：应返回 400 而不是 500 或 panic。→ 解析在 Task 4，映射在 Task 5，用例在 Task 7。
3. **路由路径带尾斜杠**（`/orders/` vs `/orders`）：应 404（不隐式兼容），且不能 panic。→ 匹配在 Task 5，用例在 Task 7。
4. **契约违约（`requires` 违反）**：应 422 且响应体是统一错误 JSON，而不是进程 panic 退出。→ 捕获在 Task 5，用例在 Task 7。
5. **同一个 rule 被两条路由引用**（如 GET 与 POST 同 rule）：应编译期报 E606，而不是生成两份 handler 悄悄跑。→ Task 3。

---

## 与设计文档的偏差（实现层收敛，均为更可判定的方式）

1. **参数绑定改为显式**：设计文档 §5.2 允许「未出现在路径里的标量参数自动当查询参数、其余自动当请求体字段」的隐式推断。本计划**取消隐式推断**：路径占位符 `{x}` 是显式绑定的语法糖；其余参数必须在路由块里写 `path x: T;` / `query x: T;` / `body x: T;`。未绑定的 rule 参数 → **E603**。理由：隐式推断在「多个标量参数」时不可判定，且会让诊断文案无法说清。
2. **状态码集合收紧**：允许 `200 / 201 / 204 / 4xx / 5xx`，其余 → E608（与设计文档一致，仅在此明确枚举）。

---

## 文件结构总览

| 文件 | 责任 |
|---|---|
| `crates/hengc/src/project.rs`（新） | `heng.toml` 迷你解析 + `Project` / `EntryMode` / `ServiceConfig` / `ProjectError` |
| `crates/hengc/src/ast.rs`（改） | `ServiceDecl` / `RouteDecl` 两个 AST 节点 |
| `crates/hengc/src/parser.rs`（改） | `parse_service_decl()` |
| `crates/hengc/src/hir.rs`（改） | `HirService` / `HirRoute` |
| `crates/hengc/src/checks/service.rs`（新） | service 块的全部静态检查（E602–E610、W110） |
| `crates/hengc/src/runtime_http.rs`（新） | 自包含 std-only 的 HTTP/1.1 + JSON 运行时（同时被 `include_str!` 复制进生成项目） |
| `crates/hengc/src/codegen.rs`（改） | `generate_service()` 生成路由与处理器；`HTTP_SOURCE` 常量 |
| `crates/hengc/src/main.rs`（改） | `--project` 选项、`new project` 子命令、build 生成新形态工程 |
| `crates/hengc/src/diagnostic.rs`（改） | E601–E610、W110 码常量 + `ALL_CODES` |
| `demo/orders/`（新） | dogfood 订单服务（`heng.toml` + 三个 `.heng`） |
| `crates/hengc/tests/*.rs`（新） | 各任务的集成测试 |

---

### Task 1: 工程模型 `heng.toml`（解析 + E601 + CLI 贯通）

**Files:**
- Create: `crates/hengc/src/project.rs`
- Modify: `crates/hengc/src/lib.rs`（`pub mod project;`）
- Modify: `crates/hengc/src/diagnostic.rs`（新增 `E601_PROJECT_INVALID`、更新 `ALL_CODES` 与其长度断言）
- Modify: `crates/hengc/src/main.rs`（`--project` 选项、`new project` 子命令、`--project` 与文件互斥的报错）
- Test: `crates/hengc/tests/project_cmd.rs`

**Interfaces:**
- Consumes: 无（起点任务）
- Produces:
  ```rust
  // crates/hengc/src/project.rs
  pub enum EntryMode { Auto, Demo, Custom }
  impl EntryMode { pub fn as_str(&self) -> &'static str; pub fn parse(s: &str) -> Option<EntryMode>; }
  pub struct ServiceConfig { pub host: String, pub port: u16, pub middleware: Option<std::path::PathBuf> }
  pub struct Project {
      pub root: std::path::PathBuf,      // heng.toml 所在目录
      pub path: std::path::PathBuf,      // heng.toml 路径
      pub name: String,
      pub db: String,                    // "memory" | "sqlite" | "postgres"
      pub entry: EntryMode,
      pub files: Vec<std::path::PathBuf>,// 相对 root，按声明顺序
      pub service: ServiceConfig,
  }
  pub struct ProjectError { pub line: usize, pub message: String }
  pub fn load_project(path: &std::path::Path) -> Result<Project, ProjectError>;
  pub fn discover_project(start: &std::path::Path) -> Option<std::path::PathBuf>; // 向上查找 heng.toml（最多 5 层）
  ```
  CLI 契约：`hengc check|contract|coverage|view|impact|spec test|build|lsp [--project <heng.toml>]`；`hengc new project --name <名字> [--in <目录>]`。
  约定：`--project` 与位置参数 `<文件>...` **互斥**（同时给 → stderr `hengc: --project 与文件路径不能同时使用`，退出码 2）；两者都不给时，若当前目录（含向上 5 层）存在 `heng.toml` 则自动使用它，否则报错。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/project_cmd.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-project-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_project_creates_skeleton() {
    let dir = tmp_dir("new_project");
    let out = hengc().args(["new", "project", "--name", "orders", "--in", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success());
    assert!(dir.join("heng.toml").exists());
    assert!(dir.join("src/main.heng").exists());
    let toml = std::fs::read_to_string(dir.join("heng.toml")).unwrap();
    assert!(toml.contains("[project]"));
    assert!(toml.contains("name = \"orders\""));
}

#[test]
fn check_uses_project_sources() {
    let dir = tmp_dir("check_project");
    std::fs::write(dir.join("heng.toml"), "[project]\nname = \"p\"\ndb = \"memory\"\nentry = \"auto\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n").unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.heng"), "type Quantity = Int(min: 1);\n").unwrap();
    let out = hengc().args(["check", "--project", dir.join("heng.toml").to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn invalid_project_reports_e601() {
    let dir = tmp_dir("bad_project");
    std::fs::write(dir.join("heng.toml"), "[project]\nname = \"p\"\nnope = 1\n").unwrap();
    let out = hengc().args(["check", "--project", dir.join("heng.toml").to_str().unwrap()]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("E601_PROJECT_INVALID"), "{}", stdout);
}

#[test]
fn project_and_files_are_mutually_exclusive() {
    let dir = tmp_dir("exclusive");
    std::fs::write(dir.join("heng.toml"), "[project]\nname = \"p\"\n").unwrap();
    let out = hengc().args(["check", "--project", dir.join("heng.toml").to_str().unwrap(), "a.heng"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--project 与文件路径不能同时使用"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test project_cmd`
Expected: FAIL —— `new project` 子命令不存在（退出码 2 / 断言失败）。

- [ ] **Step 3: 实现 `crates/hengc/src/project.rs`**

要点（签名以外的实现者自选）：
- 迷你 TOML：逐行扫描；`[section]` 切换段；`key = value`；value 支持 `"双引号字符串"`、裸串（到行尾去空白）、整数、布尔 `true/false`；`#` 开头为注释；空行忽略。
- 已知段：`[project]`（`name` 必填字符串；`db` 可选，默认 `memory`，取值 `memory|sqlite|postgres`；`entry` 可选，默认 `auto`，取值 `auto|demo|custom`）、`[service]`（`host` 默认 `127.0.0.1`；`port` 默认 `8080`；`middleware` 可选字符串路径）、`[sources]`（`files` 必填，字符串数组，元素相对 `heng.toml` 所在目录）。
- 未知段 → `ProjectError { line, message: "未知配置段 '[xxx]'" }`；未知键 → `"未知配置项 'xxx'"`；缺必填 → `"缺少配置项 'name'"`；`files` 指向不存在的文件 → `"源文件不存在: src/a.heng"`。
- `load_project` 把 `files` 解析成相对 `root` 的绝对路径（保留声明顺序，不排序）。
- `discover_project`：从 `start` 逐级向上，最多 5 层，找名为 `heng.toml` 的文件。

- [ ] **Step 4: 在 `main.rs` 接入 CLI**

要点：
- 新增全局选项 `--project <路径>`（在现有 `while idx < args.len() && args[idx].starts_with("--")` 循环里加一个分支）。
- 新增子命令 `new project`：`command == "new"` 分支里区分 `rule` 与 `project`；`new project --name X --in <dir>` 生成 `<dir>/heng.toml`（内容含 `[project] name/db/entry`、`[sources] files = ["src/main.heng"]`、可选 `[service]`）与 `<dir>/src/main.heng`（含一行注释 + 一个 `type Quantity = Int(min: 1);` 占位），**已存在则不覆盖**并报错退出码 2。
- 各命令的输入解析统一走一个新函数：
  ```rust
  fn resolve_inputs(project: Option<&str>, paths: &[String]) -> Result<InputSource, String>
  enum InputSource { Project(Box<crate::project::Project>), Files(Vec<PathBuf>) }
  ```
  规则：两者都给 → `Err("--project 与文件路径不能同时使用")`；只有 `--project` → `load_project`，失败 → 打印 `E601_PROJECT_INVALID` 诊断（text 与 `--format json` 两种形态都要有）并退出码 1；只有文件 → `Files`；都没有 → `discover_project(cwd)` 命中则用之，否则 `Err("没有指定源文件，也没有找到 heng.toml")`。
- `new rule` 子命令保持原样（`--name` / `--in`）。

- [ ] **Step 5: 更新诊断码**

- `diagnostic.rs`：新增 `pub const E601_PROJECT_INVALID: &str = "E601_PROJECT_INVALID";`
- `ALL_CODES` 追加它，长度改 16；把 `all_codes_has_no_duplicates_and_expected_length` 里的 `assert_eq!(ALL_CODES.len(), 15)` 改成 `assert_eq!(ALL_CODES.len(), 16);`。

- [ ] **Step 6: 跑测试确认通过**

Run: `cargo test -p hengc --test project_cmd`
Expected: PASS，4 个用例全绿。

- [ ] **Step 7: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/project.rs crates/hengc/src/lib.rs crates/hengc/src/diagnostic.rs crates/hengc/src/main.rs crates/hengc/tests/project_cmd.rs
git commit -m "feat: 新增 heng.toml 工程模型与 --project 选项"
```

---

### Task 2: `service` 块前端（AST → parser → HIR）

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`
- Modify: `crates/hengc/src/hir.rs`
- Test: `crates/hengc/tests/service_parse.rs`

**Interfaces:**
- Consumes: Task 1 的 `Project`（本任务不用，只做语法层）
- Produces:
  ```rust
  // crates/hengc/src/ast.rs
  #[derive(Debug, Clone)]
  pub struct ServiceDecl {
      pub name: String,
      pub routes: Vec<RouteDecl>,
      pub line: usize,
  }
  #[derive(Debug, Clone)]
  pub struct RouteDecl {
      pub method: String,        // 大写：GET/POST/PUT/PATCH/DELETE（解析期原样保存，校验在 checks 里）
      pub path: String,           // 如 "/orders/{order_id}"
      pub rule: String,
      pub response: Option<String>,   // `as <Name>`，仅文档用途
      pub bindings: Vec<ParamBindingDecl>,  // 显式绑定
      pub errors: Vec<ErrorMappingDecl>,     // 错误变体 → 状态码
      pub line: usize,
  }
  #[derive(Debug, Clone)]
  pub struct ParamBindingDecl {
      pub source: BindingSource,   // Path | Query | Body
      pub name: String,            // rule 参数名
      pub ty: String,              // 声明的类型（必须与 rule 参数类型一致）
      pub line: usize,
  }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum BindingSource { Path, Query, Body }
  #[derive(Debug, Clone)]
  pub struct ErrorMappingDecl {
      pub variant: String,
      pub status: u16,
      pub line: usize,
  }
  ```
  `ProgramAst` 新增字段 `pub services: Vec<ServiceDecl>`。

  ```rust
  // crates/hengc/src/hir.rs
  #[derive(Debug, Clone)]
  pub struct HirService { pub name: String, pub routes: Vec<HirRoute> }
  #[derive(Debug, Clone)]
  pub struct HirRoute {
      pub method: String,
      pub path: String,
      pub path_params: Vec<String>,          // 按出现顺序的占位符名
      pub rule: String,
      pub response: Option<String>,
      pub bindings: Vec<HirBinding>,
      pub errors: Vec<HirErrorMapping>,
      pub line: usize,
  }
  #[derive(Debug, Clone)]
  pub struct HirBinding { pub source: BindingSource, pub name: String, pub ty: String }
  #[derive(Debug, Clone)]
  pub struct HirErrorMapping { pub variant: String, pub status: u16 }
  ```
  `HirProgram` 新增字段 `pub services: Vec<HirService>`；`build_hir` 负责把 `ServiceDecl` 转成 `HirService` 并**从 path 模板抽出 `path_params`**（占位符形如 `{name}`）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/service_parse.rs`：

```rust
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn parses_service_with_routes_and_bindings() {
    let h = hir(r#"
        rule PlaceOrder(id: Id<Order>, qty: Int) { impl @ai {} }
        service Orders {
          route POST /orders -> PlaceOrder as Receipt {
            path id: Id<Order>;
            body qty: Int;
            error OutOfStock -> 409;
          }
        }
    "#);
    assert_eq!(h.services.len(), 1);
    assert_eq!(h.services[0].name, "Orders");
    assert_eq!(h.services[0].routes.len(), 1);
    let r = &h.services[0].routes[0];
    assert_eq!(r.method, "POST");
    assert_eq!(r.path, "/orders");
    assert_eq!(r.rule, "PlaceOrder");
    assert_eq!(r.response.as_deref(), Some("Receipt"));
    assert_eq!(r.bindings.len(), 2);
    assert_eq!(r.errors[0].variant, "OutOfStock");
    assert_eq!(r.errors[0].status, 409);
}

#[test]
fn extracts_path_placeholders_in_order() {
    let h = hir("rule R(a: Int, b: Int) { impl @ai {} } service S { route GET /x/{a}/y/{b} -> R; }");
    assert_eq!(h.services[0].routes[0].path_params, vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn service_without_block_yields_no_services() {
    assert!(hir("type Q = Int(min: 1);").services.is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test service_parse`
Expected: FAIL —— 编译错误（`HirProgram` 无 `services` 字段）。

- [ ] **Step 3: AST 节点与 parser**

- `ast.rs`：按上面的 Interfaces 写四个结构体 + `BindingSource` 枚举；`ProgramAst` 加 `pub services: Vec<ServiceDecl>`。
- `parser.rs`：
  - `parse_program` 的 `match name.as_str()` 里加 `"service" => { if let Some(s) = self.parse_service_decl() { ast.services.push(s); } }`。
  - 新增 `pub fn parse_service_decl(&mut self) -> Option<ServiceDecl>`：
    - 语法：`service <Name> { route <METHOD> <path> [-> <Rule>] [as <Name>] [ { <stmts> } ] ;?`
      - `<METHOD>` 是大写标识符 token（lexer 产出 Ident），原样保存。
      - `<path>` 是形如 `/orders/{order_id}` 的**单 token 字符串**：lexer 会把 `/orders/{order_id}` 拆成多个 token（`/`、标识符、`/`、`{`…）。**约定**：路径在源码里写成带引号的字符串 `"orders/{order_id}"`？——**不**，为可读性，路径写成**裸文本**由 parser 拼接：`/` 之后的标识符与 `{`…`}` 之间的标识符依次拼接，直到遇到 `->`、标识符 `as` 或 `;`。
      - **实现细则**：实现者写一个 `collect_path(&mut self) -> Option<String>`：循环消费 token；`/` → 追加 `/`；`Ident(s)` → 追加 `s`；`LBrace` → 消费到匹配的 `RBrace`，其中的 Ident 作为占位符名，输出 `{name}`；其它 token 停止。返回值以 `/` 开头。
    - 路由块内的语句：`path <name>: <Type>;` / `query <name>: <Type>;` / `body <name>: <Type>;` / `error <Variant> -> <int>;`。
    - 类型名读法：标识符 + 可选 `<...>`（`Id<Order>` 需要把 `<`…`>` 里的内容并进类型串）。**实现细则**：`parse_type_ref(&mut self) -> Option<String>`：读 Ident，若下一个 token 是 `LAngle`（lexer 用 `Lt`/`Gt`？——用 `TokenKind` 里实际的比较符 token 名，`<` 与 `>` 在 lexer 里叫什么就用什么）则收集到配对的 `>`，把中间内容原样拼进类型串（形如 `Id<Order>`）。
    - 错误行号：所有节点记录 `self.peek().line`。
  - `hir.rs`：`HirProgram` 加 `pub services: Vec<HirService>`；`build_hir` 里遍历 `ast.services` 构造 `HirService`；`path_params` 用 `path.split('/')` 取出 `{...}` 段去花括号。

> **注意**：本任务只保证「能解析」，不保证「语义正确」；语义检查在 Task 3。若 lexer 没有 `<` / `>` 之类的 token，用 `TokenKind::Ident` 之外的可用 token 或新增 lexer token 均可，但**新增 lexer token 必须同步 `lexer.rs` 的 token 定义**。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test service_parse`
Expected: PASS，3 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/ast.rs crates/hengc/src/parser.rs crates/hengc/src/hir.rs crates/hengc/tests/service_parse.rs
git commit -m "feat: 新增 service 块的前端解析与 HIR 节点"
```

---

### Task 3: service 块静态检查（E602–E610、W110）

**Files:**
- Create: `crates/hengc/src/checks/service.rs`
- Modify: `crates/hengc/src/checks/mod.rs`（`pub mod service;` 并在总分发函数里调用）
- Modify: `crates/hengc/src/diagnostic.rs`（新增 E602–E610、W110；`ALL_CODES` → 26）
- Test: `crates/hengc/tests/service_check.rs`

**Interfaces:**
- Consumes: Task 2 的 `HirService` / `HirRoute` / `HirBinding` / `HirErrorMapping`
- Produces:
  ```rust
  // crates/hengc/src/checks/service.rs
  pub fn check_service(hir: &HirProgram) -> Vec<Diagnostic>;
  ```
  诊断码与含义（`rule` 字段填被引用的 rule 名或 `"service"`）：

  | 码 | 触发条件 |
  |---|---|
  | E602 | HTTP 方法不在 {GET,POST,PUT,PATCH,DELETE}；或路径不是以 `/` 开头的合法模板（空段、占位符名非法） |
  | E603 | rule 参数未绑定 / 同一参数被绑定多次 / 绑定名不是 rule 参数 / 显式绑定类型与 rule 参数类型不一致 |
  | E604 | 路由引用的 rule 不存在 |
  | E605 | 同一 service 内 `METHOD + path` 重复 |
  | E606 | 同一 rule 被多条路由引用 |
  | E607 | rule 返回 `Result<T, E>` 时，错误枚举 `E` 的某个变体没有 `error <Variant> -> <code>` 映射 |
  | E608 | 状态码不在 {200,201,204,4xx,5xx} |
  | E609 | rule 不是 `Result` 返回，却写了 `error ... ->` 映射 |
  | E610 | rule 参数类型无法从 HTTP 绑定（只支持 Int / Decimal / Text / Bool / `Id<T>` / enum / 上述的 `Option<>`；schema 结构体不支持） |
  | W110 | 项目存在 service 块，但工程 `entry = "demo"`（提示服务不会启动） |

  **类型可绑定性判定**：先用 HIR 的 `HirTypeKind` 解析别名链（`hir.types` 里 `HirTypeKind::Alias{target}` 递归展开，深度上限 16），得到 `Int | Decimal | Text | Bool | Id | Enum | Option<T>`。`Text`/`Bool` 在 HIR 里没有对应 `HirTypeKind` 变体——**因此判定改为基于 `HirRule.params[].ty` 的类型名字符串**：
  - 以 `Id<` 开头 → Id；
  - 等于 `Int` / `Decimal` / `Text` / `Bool` → 标量；
  - 在 `hir.enums` 里能查到名字 → enum；
  - `Option<...>` → 递归判定内层；
  - 其它（含 schema 实体名）→ 不可绑定（E610）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/service_check.rs`：

```rust
use hengc::checks::service::check_service;
use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn codes(src: &str) -> Vec<String> {
    let h = build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program());
    check_service(&h).into_iter().map(|d| d.code.to_string()).collect()
}

#[test]
fn unknown_rule_is_e604() {
    assert!(codes("service S { route GET /a -> NoSuchRule; }").contains(&"E604_UNKNOWN_RULE".to_string()));
}

#[test]
fn duplicate_route_is_e605() {
    let c = codes("rule R() { impl @ai {} } service S { route GET /a -> R; route GET /a -> R; }");
    assert!(c.contains(&"E605_DUPLICATE_ROUTE".to_string()));
}

#[test]
fn same_rule_two_routes_is_e606() {
    let c = codes("rule R() { impl @ai {} } service S { route GET /a -> R; route POST /b -> R; }");
    assert!(c.contains(&"E606_RULE_ROUTED_TWICE".to_string()));
}

#[test]
fn unmapped_error_variant_is_e607() {
    let c = codes("enum E { A; B; } rule R(): Result<Int, E> { impl @ai {} } service S { route GET /a -> R { error A -> 409; } }");
    assert!(c.contains(&"E607_ERROR_VARIANT_UNMAPPED".to_string()));
}

#[test]
fn illegal_status_is_e608() {
    let c = codes("enum E { A; } rule R(): Result<Int, E> { impl @ai {} } service S { route GET /a -> R { error A -> 999; } }");
    assert!(c.contains(&"E608_INVALID_STATUS".to_string()));
}

#[test]
fn unbound_param_is_e603() {
    let c = codes("rule R(qty: Int) { impl @ai {} } service S { route GET /a -> R; }");
    assert!(c.contains(&"E603_PARAM_BINDING_INVALID".to_string()));
}

#[test]
fn illegal_method_is_e602() {
    let c = codes("rule R() { impl @ai {} } service S { route FETCH /a -> R; }");
    assert!(c.contains(&"E602_INVALID_ROUTE".to_string()));
}

#[test]
fn non_bindable_param_type_is_e610() {
    let c = codes("schema { Order { id: Int; } } rule R(o: Order) { impl @ai {} } service S { route GET /a -> R { body o: Order; } }");
    assert!(c.contains(&"E610_PARAM_TYPE_NOT_BINDABLE".to_string()));
}

#[test]
fn clean_service_has_no_diagnostics() {
    let c = codes("enum E { A; } rule R(id: Id<Order>, qty: Int): Result<Int, E> { impl @ai {} } service S { route POST /orders -> R { path id: Id<Order>; body qty: Int; error A -> 409; } }");
    assert!(c.is_empty(), "{:?}", c);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test service_check`
Expected: FAIL —— `checks::service` 模块不存在。

- [ ] **Step 3: 实现 `checks/service.rs`**

要点：
- 遍历 `hir.services` → 逐条 `hir.routes` 校验。
- 规则查找：`hir.rules.iter().find(|r| r.name == route.rule)`；找不到 → E604（`rule` 字段填 `route.rule`），并 `continue`（不再对该路由做后续检查，避免噪声）。
- rule 返回类型解析：形如 `Result<T, E>`（`HirRule.return_type: Option<String>`）→ 拆出 `T` 与 `E`（按顶层逗号切分，`Result` 只有两个参数）。
- E607：`E` 在 `hir.enums` 里查到 → 其全部变体都必须在 `route.errors` 里有映射；`E` 查不到 → 不报 E607（未知错误类型由其它检查负责）。
- E603 判定：
  - 绑定来源集合：路径占位符名（`route.path_params`）+ 显式 `path` 绑定 = 路径来源；`query` 绑定 = 查询来源；`body` 绑定 = 体来源。
  - 同一参数出现在多个来源 → E603。
  - 显式绑定的名字不是 rule 参数 → E603。
  - 显式绑定类型串 ≠ rule 参数类型串（字符串相等即可） → E603。
  - rule 参数没被任何来源绑定 → E603。
  - 路径占位符名不是 rule 参数 → E603。
- E610：按上面的类型名字符串判定规则参数是否可绑定。
- W110：由 `project::Project.entry` 决定，**不属于 `check_service`**——放在 `checks::service::check_service_with_project(hir, entry: EntryMode)`：
  ```rust
  pub fn check_service_with_project(hir: &HirProgram, entry: crate::project::EntryMode) -> Vec<Diagnostic>;
  ```
  `check_service(hir)` 等价于 `check_service_with_project(hir, EntryMode::Auto)`。
- 在 `checks/mod.rs` 的总入口里调用 `check_service(&hir)`，让 `hengc check` 能报出这些码（注意：总入口可能按文件分批调用——**一次 service 检查必须看到全部 rule**，因此 service 检查只应在**整批 AST 合并后的 HIR** 上跑一次；若现有分发是逐文件调用，则在合并后的 HIR 上再调一次，必要时在 `checks/mod.rs` 增加一个「项目级检查」入口）。
- 诊断码常量（`diagnostic.rs` 的 `codes` 模块，**命名按下表**）：
  ```
  E602_INVALID_ROUTE
  E603_PARAM_BINDING_INVALID
  E604_UNKNOWN_RULE
  E605_DUPLICATE_ROUTE
  E606_RULE_ROUTED_TWICE
  E607_ERROR_VARIANT_UNMAPPED
  E608_INVALID_STATUS
  E609_ERROR_MAPPING_ON_NON_RESULT
  E610_PARAM_TYPE_NOT_BINDABLE
  W110_SERVICE_ENTRY_IS_DEMO
  ```
  `ALL_CODES` 追加这 10 个 → 长度 26；同步更新 `diagnostic.rs` 里的长度断言。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test service_check`
Expected: PASS，9 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/checks crates/hengc/src/diagnostic.rs crates/hengc/tests/service_check.rs
git commit -m "feat: 新增 service 块静态检查（E602–E610、W110）"
```

---

### Task 4: 运行时 `runtime_http.rs`（HTTP/1.1 + JSON，零依赖）

**Files:**
- Create: `crates/hengc/src/runtime_http.rs`
- Modify: `crates/hengc/src/codegen.rs`（新增 `pub const HTTP_SOURCE: &str = include_str!("runtime_http.rs");`）
- Test: `crates/hengc/tests/runtime_http.rs`（**直接测 hengc crate 里的模块**，不测生成项目）

**Interfaces:**
- Consumes: 无（自包含模块）
- Produces:
  ```rust
  // crates/hengc/src/runtime_http.rs（自包含：只用 std，不得出现 crate:: 路径）
  #[derive(Debug, Clone)]
  pub struct Request { pub method: String, pub path: String, pub query: Vec<(String, String)>, pub body: Vec<u8> }
  #[derive(Debug, Clone)]
  pub struct Response { pub status: u16, pub content_type: String, pub body: String }
  impl Response {
      pub fn json(status: u16, body: String) -> Response;      // content_type = "application/json"
      pub fn text(status: u16, body: String) -> Response;
  }
  pub trait Dispatch { fn dispatch(&mut self, req: &Request) -> Response; }
  #[derive(Debug, Clone, PartialEq)]
  pub enum Json { Null, Bool(bool), Int(i64), Float(f64), Str(String), Arr(Vec<Json>), Obj(Vec<(String, Json)>) }
  impl Json {
      pub fn get(&self, key: &str) -> Option<&Json>;
      pub fn as_str(&self) -> Option<&str>;
      pub fn as_i64(&self) -> Option<i64>;
      pub fn as_bool(&self) -> Option<bool>;
      pub fn as_obj(&self) -> Option<&Vec<(String, Json)>>;
  }
  pub fn parse_json(s: &str) -> Result<Json, String>;
  pub fn json_to_string(v: &Json) -> String;
  pub fn read_request(stream: &mut impl std::io::Read) -> std::io::Result<Option<Request>>; // None = 对端关闭
  pub fn write_response(w: &mut impl std::io::Write, resp: &Response) -> std::io::Result<()>;
  pub fn serve<D: Dispatch + Send + 'static>(app: D, host: &str, port: u16) -> std::io::Result<()>;
  pub fn error_body(code: &str, message: &str, context: Option<&str>) -> String; // 统一错误 JSON
  ```
  **自包含约束**：`runtime_http.rs` 会被 `include_str!` 复制进生成项目，因此**不得**引用 `crate::` 下任何东西，不得引用 hengc 的其它模块；只用 `std::`。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/runtime_http.rs`：

```rust
use hengc::runtime_http::*;

#[test]
fn parses_flat_json_object() {
    let v = parse_json(r#"{"qty": 3, "name": "x", "ok": true, "none": null}"#).unwrap();
    assert_eq!(v.get("qty").and_then(|j| j.as_i64()), Some(3));
    assert_eq!(v.get("name").and_then(|j| j.as_str()), Some("x"));
    assert_eq!(v.get("ok").and_then(|j| j.as_bool()), Some(true));
    assert_eq!(v.get("none"), Some(&Json::Null));
}

#[test]
fn parses_nested_json() {
    let v = parse_json(r#"{"a": {"b": [1, 2, {"c": "d"}]}}"#).unwrap();
    let arr = v.get("a").and_then(|j| j.get("b")).unwrap();
    assert_eq!(arr.as_obj().is_none(), true);
}

#[test]
fn rejects_trailing_garbage() {
    assert!(parse_json("{} {}").is_err());
    assert!(parse_json("{\"a\":}").is_err());
}

#[test]
fn serializes_id_as_string() {
    assert_eq!(json_to_string(&Json::Str("42".to_string())), "\"42\"");
}

#[test]
fn reads_http_request_with_body() {
    let raw = b"POST /orders?qty=2 HTTP/1.1\r\nHost: x\r\nContent-Length: 13\r\n\r\n{\"qty\": 3}\n";
    let mut buf = raw.as_slice();
    let req = read_request(&mut buf).unwrap().unwrap();
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/orders");
    assert!(req.query.iter().any(|(k, v)| k == "qty" && v == "2"));
    assert_eq!(String::from_utf8_lossy(&req.body), "{\"qty\": 3}\n");
}

#[test]
fn writes_response_with_status_and_body() {
    let mut out = Vec::new();
    write_response(&mut out, &Response::json(409, "{\"error\":\"x\"}".to_string())).unwrap();
    let s = String::from_utf8(out).unwrap();
    assert!(s.starts_with("HTTP/1.1 409 "));
    assert!(s.contains("Content-Type: application/json"));
    assert!(s.ends_with("{\"error\":\"x\"}"));
}

#[test]
fn error_body_has_stable_shape() {
    let b = error_body("OutOfStock", "库存不足", None);
    let v = parse_json(&b).unwrap();
    assert_eq!(v.get("error").and_then(|e| e.get("code")).and_then(|c| c.as_str()), Some("OutOfStock"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test runtime_http`
Expected: FAIL —— 模块 `hengc::runtime_http` 不存在。

- [ ] **Step 3: 实现 `runtime_http.rs`**

要点：
- **JSON 解析**：递归下降；对象/数组/字符串（含 `\"` `\\` `\n` `\t` `\uXXXX` 转义）/数字（整数与小数）/`true`/`false`/`null`；解析完必须**没有剩余非空白字符**；深度上限 64。
- **JSON 序列化**：对象按插入顺序输出；字符串转义 `"` `\` 控制字符；浮点用 `{:?}` 形式。
- **HTTP 读取**：读请求行 `METHOD SP PATH SP HTTP/1.1 CRLF`；读头直到空行；`Content-Length` 决定体长度（无该头 → 体为空）；path 里的 `?` 之后是 query，按 `&` 拆 `k=v`，`v` 做百分号解码（`%XX` → 字节，UTF-8 lossy）。
- **HTTP 写回**：`HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n{body}`；reason 表至少含 200/201/204/400/404/409/422/500。
- **serve**：绑定 `TcpListener`；每连接 `std::thread::spawn`；应用实例放 `Arc<Mutex<D>>`；读完请求 → `app.lock().dispatch(&req)` → 写回 → 关闭连接。`serve` 阻塞；端口 0 时（测试用）由调用方先 `bind` 拿到端口再传入——因此另提供：
  ```rust
  pub fn bind(host: &str, port: u16) -> std::io::Result<std::net::TcpListener>;
  pub fn serve_listener<D: Dispatch + Send + 'static>(app: D, listener: std::net::TcpListener) -> std::io::Result<()>;
  ```
  `serve` = `bind` + `serve_listener`。
- 模块内不得出现 `crate::` 路径。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test runtime_http`
Expected: PASS，7 个用例全绿。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/runtime_http.rs crates/hengc/src/codegen.rs crates/hengc/tests/runtime_http.rs
git commit -m "feat: 新增零依赖 HTTP/JSON 运行时 runtime_http"
```

---

### Task 5: codegen 生成路由与处理器 + `hengc build` 新形态

**Files:**
- Modify: `crates/hengc/src/codegen.rs`（新增 `generate_service()`）
- Modify: `crates/hengc/src/main.rs`（build 写 `runtime_http.rs`、新 `main.rs`、`Cargo.toml` 名字、hooks 文件复制）
- Test: `crates/hengc/tests/service_build.rs`

**Interfaces:**
- Consumes: Task 2 的 `HirService` / `HirRoute`；Task 4 的 `runtime_http` API（`Request` / `Response` / `Dispatch` / `Json` / `error_body`）
- Produces:
  ```rust
  // crates/hengc/src/codegen.rs
  pub fn generate_service(hir: &HirProgram) -> String;   // 生成到 app.rs 的尾部
  ```
  生成物（写进生成项目的 `src/app.rs`）形如：
  ```rust
  pub struct RouteInfo { pub method: &'static str, pub path: &'static str, pub rule: &'static str }
  pub static ROUTES: &[RouteInfo] = &[ RouteInfo { method: "POST", path: "/orders", rule: "PlaceOrder" } ];
  impl Dispatch for App {
      fn dispatch(&mut self, req: &Request) -> Response { /* 路由匹配 + 参数绑定 + 调用 rule */ }
  }
  ```
  约定：
  - 路由匹配：先按 `method` 精确匹配，再按路径分段匹配（`{name}` 段捕获为参数）；**尾斜杠不兼容**（`/orders/` ≠ `/orders`）。
  - 参数取值：路径参数取自捕获段；query 参数取自 query 串；body 参数取自请求体 JSON 的**顶层字段**（请求体必须是 JSON object，否则 400）。
  - 类型转换（编译期按 rule 参数类型生成代码）：
    - `Int` / `Decimal` → JSON number（`as_i64`，缺字段或非数字 → 400）；
    - `Text` → JSON string；
    - `Bool` → JSON bool；
    - `Id<T>` → JSON **string**（`"12"` → 内部整数；非法 → 400）；
    - enum → JSON string（变体名，不匹配 → 400）；
    - `Option<T>` → 字段缺失或 null → `None`，否则按 T 转换。
  - 缺参数 / 类型不符 → **400**，响应体为 `error_body("BadRequest", ...)`。
  - 调用 rule：`std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { let mut ctx = XxxCtx::new(&mut app); rule_fn(&mut ctx, args...) }))`。
    - panic → 取 panic 消息（`downcast_ref::<&str>()` 或 `downcast_ref::<String>()`）：
      - 含 `requires violated` → **422**；
      - 含 `check violated` → **409**；
      - 其它 → **500**；
      - 响应体统一 `error_body(code, message, Some(context))`，其中 context 为 panic 消息全文。
  - rule 返回 `Err(variant)` → 按 `error <Variant> -> <code>` 映射的**状态码**应答，响应体 `error_body(variant_name, "rule 返回错误", None)`；
  - rule 返回 `Ok(v)` → 序列化：
    - state / enum → 变体名字符串；
    - `Int` / `Decimal` → number；
    - `Text` → string；`Bool` → bool；
    - `Id<T>` → **string**；
    - `Option<T>` → null 或内层；
    - 状态码：成功一律 **200**（`204` 仅当 rule 返回 `Option` 且值为 `None`——**本阶段统一 200**，简化）。
  - `main.rs` 生成形态：
    - `entry = "auto"` 且存在 service 块 → `main` 启动服务：`heng_app::runtime_http::serve(app, host, port)`，host/port 读环境变量 `HENG_HOST` / `HENG_PORT`（默认 `127.0.0.1:8080`）；
    - `entry = "auto"` 但无 service 块 → 保持现有 `print_api(); run_demo();`；
    - `entry = "demo"` → 保持现有 `print_api(); run_demo();`；
    - `entry = "custom"` → 复制项目里的 `custom_main.rs` 到生成项目 `src/main.rs`（不存在则报错退出码 2）。
  - `Cargo.toml` 的 `name` 取自 `heng.toml` 的 `[project].name`（当前硬编码 `heng_app`）；生成的可执行文件名随之变化。
  - 生成项目新增 `src/runtime_http.rs`（内容 = `HTTP_SOURCE`），`src/lib.rs` 增加 `pub mod runtime_http;`。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/service_build.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

#[test]
fn build_generates_service_project_with_routes() {
    let dir = std::env::temp_dir().join("hengc-service-build");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("heng.toml"), "[project]\nname = \"ordersvc\"\nentry = \"auto\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n").unwrap();
    std::fs::write(dir.join("src/a.heng"), r#"
        type SkuId = Id<Sku>;
        type Qty = Int(min: 1);
        enum OrderError { OutOfStock; }
        schema { Sku { id: SkuId; available_qty: Int; } }
        rule PlaceOrder(sku_id: SkuId, qty: Qty): Result<Int, OrderError> {
          contract { requires(qty >= 1); }
          effects { write(db.Sku, by: sku_id, max_rows: 1, versioned); }
          impl @ai { db.Sku.set_available(id: sku_id, available_qty: qty); return Ok(qty); }
        }
        service Orders { route POST /orders -> PlaceOrder { path sku_id: SkuId; body qty: Qty; error OutOfStock -> 409; } }
    "#).unwrap();
    let out = hengc().args(["build", "--project", dir.join("heng.toml").to_str().unwrap(), "--out", dir.join("out").to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let app = std::fs::read_to_string(dir.join("out/src/app.rs")).unwrap();
    assert!(app.contains("ROUTES"));
    assert!(app.contains("impl Dispatch for App"));
    let main_rs = std::fs::read_to_string(dir.join("out/src/main.rs")).unwrap();
    assert!(main_rs.contains("serve"));
    assert!(dir.join("out/src/runtime_http.rs").exists());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test service_build`
Expected: FAIL —— 生成项目里没有 `ROUTES` / `runtime_http.rs`。

- [ ] **Step 3: 实现 `generate_service()`**

要点：
- 无 service 块 → 返回空串。
- 路由匹配用生成代码里的 `match (req.method.as_str(), path_segments)`，路径模板在编译期切成 `Vec<Segment>`（`Lit(&'static str)` / `Param(&'static str)`）。
- 参数转换按 rule 参数类型生成**逐参数**的 Rust 代码；类型名从 `HirRoute.bindings` 的 `ty` 拿到（字符串），用 `match ty` 分派到 Int / Text / Bool / Id / enum / Option 分支。
- rule 的 Rust 函数名：复用 codegen 既有的 `snake(&rule.name)` 命名规则；ctx 类型名：既有规则的 `format!("{}Ctx", pascal_case(&fn_name))`。
- `catch_unwind` 包裹调用；panic 消息分类按上文。
- `Ok` 值序列化：按 rule 返回类型的 `Ok` 类型分派。

- [ ] **Step 4: 改造 `hengc build`**

要点：
- 读 `Project`（Task 1 的 `resolve_inputs`），用 `project.name` 作为 crate 名、`project.db` 作为后端（**命令行 `--db` 优先于 `heng.toml` 的 `db`**）、`project.entry` 决定 main 形态、`project.files` 作为源文件列表。
- 写 `src/runtime_http.rs`（`hengc::codegen::HTTP_SOURCE`）；`src/lib.rs` 增加 `pub mod runtime_http;`。
- `src/app.rs` 追加 `generate_service(&hir)` 的产物。
- `entry = "custom"`：从项目根读 `custom_main.rs` 复制为生成项目的 `src/main.rs`；文件不存在 → stderr 提示并退出码 2。

- [ ] **Step 5: 跑测试确认通过**

Run: `cargo test -p hengc --test service_build`
Expected: PASS。

- [ ] **Step 6: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/codegen.rs crates/hengc/src/main.rs crates/hengc/tests/service_build.rs
git commit -m "feat: 生成 HTTP 服务（路由表、参数绑定、错误映射）"
```

---

### Task 6: middleware 钩子（鉴权预留）

**Files:**
- Modify: `crates/hengc/src/main.rs`（build 复制 hooks 文件）
- Modify: `crates/hengc/src/codegen.rs`（`generate_service` 里按 `has_middleware` 生成调用点）
- Test: `crates/hengc/tests/service_middleware.rs`

**Interfaces:**
- Consumes: Task 5 的生成形态；Task 1 的 `ServiceConfig.middleware`
- Produces:
  ```rust
  // crates/hengc/src/codegen.rs
  pub fn generate_service_with_hooks(hir: &HirProgram, has_middleware: bool) -> String;
  ```
  生成项目侧契约（用户手写 `src/hooks.rs`）：
  ```rust
  use heng_app::runtime_http::{Request, Response};
  pub fn before_request(req: &Request) -> Option<Response> { None }  // None = 放行
  ```
  - `heng.toml` 的 `[service] middleware = "src/hooks.rs"` 指定钩子文件（相对项目根）。
  - build 时把该文件复制到生成项目 `src/hooks.rs`，并在 `src/lib.rs` 加 `pub mod hooks;`。
  - 有钩子时，生成的 `dispatch` 在**匹配到路由之后、调用 rule 之前**调用 `crate::hooks::before_request(req)`；返回 `Some(resp)` 则直接返回该响应（不调用 rule）。
  - 没有钩子文件 → 生成代码里**不出现**任何 hooks 调用（生成项目照常编译运行）。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/service_middleware.rs`：

```rust
#[test]
fn build_copies_hooks_and_generates_call_site() {
    // 造一个带 [service] middleware = "src/hooks.rs" 的项目
    // build 后断言：out/src/hooks.rs 存在；out/src/app.rs 含 "before_request"
}

#[test]
fn build_without_hooks_has_no_hook_call() {
    // 同样项目但没有 middleware 配置
    // build 后断言：out/src/app.rs 不含 "before_request"
}
```

（两个用例的完整构造代码按 `service_build.rs` 的写法照抄并裁剪；文件路径、断言字符串必须与上面一致。）

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test service_middleware`
Expected: FAIL —— 钩子文件未被复制。

- [ ] **Step 3: 实现钩子复制与调用点生成**

- `main.rs` build：读 `project.service.middleware`；存在 → 复制到生成项目 `src/hooks.rs`，`src/lib.rs` 加 `pub mod hooks;`；`codegen::generate_service_with_hooks(&hir, true)`；不存在 → `generate_service_with_hooks(&hir, false)`。
- `codegen.rs`：`generate_service(hir)` 保留为 `generate_service_with_hooks(hir, false)` 的别名，保持 Task 5 的调用点不变。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p hengc --test service_middleware`
Expected: PASS。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/main.rs crates/hengc/src/codegen.rs crates/hengc/tests/service_middleware.rs
git commit -m "feat: 预留服务 middleware 钩子"
```

---

### Task 7: dogfood 订单服务 + 端到端 HTTP 测试

**Files:**
- Create: `demo/orders/heng.toml`
- Create: `demo/orders/src/models.heng`
- Create: `demo/orders/src/rules.heng`
- Create: `demo/orders/src/service.heng`
- Test: `crates/hengc/tests/service_e2e.rs`
- Modify: `demo/run.sh`（增加第 11 步：启动订单服务并打一次请求）

**Interfaces:**
- Consumes: Task 5 的 build 产物与 HTTP 行为；Task 6 的钩子（订单示例**不带**钩子）
- Produces: `demo/orders/` 一个可 `hengc build` + 运行 + 被 e2e 测试驱动的订单服务

  `demo/orders/src/models.heng`：
  ```
  type SkuId = Id<Sku>;
  type OrderId = Id<Order>;
  type Quantity = Int(min: 1);

  enum OrderError { OutOfStock; NotFound; AlreadyCancelled; }

  state OrderStatus { Draft; Placed; Cancelled; }

  schema {
    Sku { id: SkuId; available_qty: Int; }
    Order { id: OrderId; sku_id: SkuId; qty: Quantity; status: OrderStatus; }
  }
  ```
  `demo/orders/src/rules.heng`：`PlaceOrder(sku_id, qty)`、`CancelOrder(order_id)`、`GetOrder(order_id)` 三条 rule，各自带 `contract`（`requires` / `checks` / `ensures`）与 `effects`（`read` / `write` / `transition`）。
  `demo/orders/src/service.heng`：
  ```
  service Orders {
    route POST /orders -> PlaceOrder as OrderReceipt {
      path sku_id: SkuId;
      body qty: Quantity;
      error OutOfStock -> 409;
      error NotFound -> 404;
    }
    route GET /orders/{order_id} -> GetOrder {
      path order_id: OrderId;
      error NotFound -> 404;
    }
    route POST /orders/{order_id}/cancel -> CancelOrder {
      path order_id: OrderId;
      error NotFound -> 404;
      error AlreadyCancelled -> 409;
    }
  }
  ```

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/service_e2e.rs`：

```rust
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn request(port: u16, raw: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let status: u16 = buf.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn post(port: u16, path: &str, body: &str) -> (u16, String) {
    request(port, &format!("POST {} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{}", path, body.len(), body))
}

#[test]
fn order_service_answers_http_requests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::env::temp_dir().join("hengc-orders-e2e");
    let _ = std::fs::remove_dir_all(&out);
    let build = hengc().args(["build", "--project", root.join("demo/orders/heng.toml").to_str().unwrap(), "--out", out.to_str().unwrap()]).output().unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));

    // 启动服务（端口 0 → 由子进程打印实际端口）
    let mut child = Command::new(out.join("target/debug/orders")).env("HENG_PORT", "0").stdout(Stdio::piped()).spawn().unwrap();
    // 读第一行拿到实际端口
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port: u16 = line.trim().rsplit(':').next().unwrap().parse().unwrap();
    ...
}
```

**约定**：生成的 `main.rs` 在 `entry = "auto"` 时，**必须**先打印一行 `listening on 127.0.0.1:{port}`（实际端口，`HENG_PORT=0` 时取系统分配端口）再进入服务循环；e2e 测试据此拿端口。

同一测试文件里追加的断言（每条一个 `#[test]`，或在一个测试内顺序断言）：

| 场景 | 请求 | 期望 |
|---|---|---|
| 下单成功 | `POST /orders` 体 `{"sku_id":"1","qty":2}` | 200，body 是 JSON，`qty` 为 2 |
| 库存不足 | 同上但 `qty` 超库存 | 409，body 含 `OutOfStock` |
| 非法 JSON 体 | 体 `{` | 400 |
| 体缺字段 | 体 `{}` | 400 |
| 违反 requires（qty=0） | 体 `{"sku_id":"1","qty":0}` | 422（**Review Focus #4**） |
| 查单 | `GET /orders/1` | 200 |
| 查不存在的单 | `GET /orders/999` | 404 |
| 尾斜杠 | `GET /orders/1/` | 404（**Review Focus #3**） |
| 非法状态跃迁（重复取消） | 连续两次 `POST /orders/1/cancel` | 第二次 409，body 含 `AlreadyCancelled` |
| Id 用 string 输入 | 上面下单用例已用 string | 通过（**Review Focus #1**） |

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test service_e2e`
Expected: FAIL —— `demo/orders` 不存在 / 服务未监听。

- [ ] **Step 3: 写 `demo/orders/` 四个文件**

- `heng.toml`：
  ```toml
  [project]
  name = "orders"
  db = "memory"
  entry = "auto"

  [service]
  host = "127.0.0.1"
  port = 8080

  [sources]
  files = ["src/models.heng", "src/rules.heng", "src/service.heng"]
  ```
- `src/models.heng`：按 Interfaces 里的内容。
- `src/rules.heng`：三条 rule。**注意**：`PlaceOrder` 需要能判定「库存不足」→ 读 `db.Sku`、写 `db.Sku` 与 `db.Order`、跃迁 `OrderStatus`；`CancelOrder` 跃迁 `Placed -> Cancelled`，对已取消的单返回 `AlreadyCancelled`；`GetOrder` 只读。
- `src/service.heng`：按 Interfaces 里的内容。

- [ ] **Step 4: 生成项目启动时打印端口**

- `codegen::generate_service_with_hooks` 生成的 `main.rs`（由 `main.rs` 里的 `project_main_rs` 负责拼装）必须：
  - `entry = "auto"` 且有 service → 绑定监听器（`runtime_http::bind(host, port)`），打印 `listening on {host}:{实际端口}`（用 `listener.local_addr()` 取实际端口），再 `serve_listener`。
- 端口来源：`HENG_PORT` 环境变量优先，其次 `heng.toml` 的 `[service].port`，默认 8080。

- [ ] **Step 5: 跑测试确认通过**

Run: `cargo test -p hengc --test service_e2e`
Expected: PASS，全部场景通过。

- [ ] **Step 6: 更新 `demo/run.sh`**

- 增加第 11 步：`hengc build --project demo/orders/heng.toml --out /tmp/heng-orders` → 启动 → 用 `curl` 打一次 `POST /orders` → 打印响应 → 结束进程（环境无 `curl` 时打印提示并跳过该步，不让 demo 失败）。
- 保持原有 1–10 步不变。

- [ ] **Step 7: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add demo/orders demo/run.sh crates/hengc/src/codegen.rs crates/hengc/src/main.rs crates/hengc/tests/service_e2e.rs
git commit -m "feat: 新增订单服务 dogfood 示例与 HTTP 端到端测试"
```

---

### Task 8: 发布准备与文档

**Files:**
- Create: `CHANGELOG.md`
- Modify: `README.md`、`README.en.md`、`docs/guide.md`
- Modify: `crates/hengc/Cargo.toml`（若需要补 metadata）
- Test: 无新测试（本任务以命令验证）

**Interfaces:**
- Consumes: Task 1–7 的全部产物
- Produces: 可发布的 crate 元数据 + 与实现一致的三份文档

- [ ] **Step 1: 跑 `cargo publish --dry-run` 看当前缺什么**

Run: `cargo publish --dry-run --allow-dirty`
Expected: 可能报缺少 `readme` 字段或 README 命名；记录报错内容。

- [ ] **Step 2: 补 `crates/hengc/Cargo.toml` 元数据**

- 加 `readme = "README.md"`、`rust-version`（已有 `1.98`）、`documentation`/`keywords` 视情况补；**不得**新增依赖。

- [ ] **Step 3: 写 `CHANGELOG.md`**

- 标题 `# Changelog`，首节 `## [0.1.0] - 2026-12-23`，分「Added / Changed / Known limitations」三组，内容与本阶段实际交付一致（含 `heng.toml`、`service` 块、HTTP 服务、middleware 钩子）。

- [ ] **Step 4: 更新 `README.md`**

- 「当前能力」加一条：**声明式 HTTP 服务**（`service` 块 → 生成 HTTP 服务；路由 ↔ rule 一一对应；参数与错误映射在编译期校验）。
- 「快速开始」加一段：
  ```bash
  hengc new project --name orders --in /tmp/orders
  # 编辑 src/*.heng，声明 service 块
  hengc build --project /tmp/orders/heng.toml --out /tmp/orders/out
  /tmp/orders/out/target/debug/orders   # 启动 HTTP 服务
  ```
- 「命令一览」补 `--project`、`new project`。
- 「状态与路线图」：M5 行标记为「进行中/已完成」（按实际交付情况如实写）。

- [ ] **Step 5: 同步 `README.en.md`**

- 与 README.md 逐节对应地补同样的内容（英文）。

- [ ] **Step 6: 更新 `docs/guide.md`**

- 新增一节「12. 项目与服务」：heng.toml 字段表、service 块语法、参数绑定规则、状态码映射表、错误 JSON 形状、middleware 钩子写法。
- 「常见问题与限制」补：为什么生成的程序现在默认启动 HTTP 服务（`entry` 三态）、如何切回 demo。

- [ ] **Step 7: 验证 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo publish --dry-run --allow-dirty   # 必须通过（不真发）
git add CHANGELOG.md README.md README.en.md docs/guide.md crates/hengc/Cargo.toml
git commit -m "docs: 补充工程模型与服务用法，准备 v0.1.0 发布"
```

---

## 收尾（全部任务完成后）

- [ ] `cargo test --workspace` 全绿、`bash demo/run.sh` 跑通。
- [ ] 在 `docs/superpowers/specs/2026-12-23-service-and-project-model-design.md` 末尾追加「实施结果」小节：实际交付了什么、与设计的偏差（隐式绑定取消等）。
- [ ] 提交：`git commit -m "docs: 记录 B 阶段实施结果"`。
- [ ] **立即进入 A 阶段**（语言能力：`function` / `import` / 循环 / trait），按 `docs/design/overview.md` 的 v0.2 方向另起设计文档与计划（用户已拍板 B 完成后立刻进 A）。
