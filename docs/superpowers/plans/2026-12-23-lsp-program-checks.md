# 实施计划：把 service / function / modules 三项检查接进 LSP（`check_texts`）

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `checks::check_texts`（LSP 项目级检查入口）跑齐 service / function / modules 三组程序级检查，诊断归属到正确文件，并与 CLI `hengc check` 结论一致。

**Architecture:** 只在 `crates/hengc/src/checks/mod.rs` 的 `check_texts` 内扩展：循环里加两个单文件 function 检查 + owner 映射扩展 + 收集 AST/ModuleUnit；循环后在合并 HIR 上跑 `service::check_service`、`function::check_function_program`、`modules::check_modules`，按 owner 归属。CLI 侧不动，用一致性测试锁等价。

**Tech Stack:** Rust 1.98 / edition 2021；无新依赖。

**Spec:** `docs/superpowers/specs/2026-12-23-lsp-program-checks-design.md`（已批准）

---

## Global Constraints

- 不改 CLI 侧行为（`main.rs` 的三处追加不动）；不改既有 `E101`/`E201`/`E5xx` 等检查逻辑。
- 不新增诊断码（`ALL_CODES` 保持 37；`spec_sync` 不用改）。
- `service::check_service` 在 LSP 里用 `EntryMode::Auto`（`W110` 不会出现——LSP 没有 `heng.toml`）。
- 只做诊断，不做补全/悬停/跳转。
- 每个任务结束：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿后提交（中文提交信息）。

---

## Review Focus

1. **`E803` 必须归属到引用方文件**（漏 import 的那个），不是声明方。→ Task 1 测试断言 `rules.heng` 路径上有 `E803`。
2. **`let x: T` 注解 / `db.` 实体的引用已在 modules 检查里**（上一刀做的）；这里要保证 LSP 通道的 `ModuleUnit.name` 用**文件 stem**、`imports` 用 `ast.imports` 的模块名列表——错了两边结论就不一致。→ Task 1 一致性测试。
3. **既有 LSP 多文件测试**（`lsp_project.rs` / `lsp_project_e2e.rs`）现在会多出新诊断（如 `E802`/`E803`）；要逐个跑过、按语义升级（给跨文件引用补 `pub` + `import`），不能删断言。→ Task 1 Step 4。
4. **`check_texts` 与 CLI 的 `code|rule|line` 集合相等**：本刀的核心契约。→ Task 1 一致性测试。
5. **`diagnostics_match_cli_for_project` 比对的是库函数 `checks::check_files`**（非 CLI main），单文件无模块语法 → 新检查零诊断，不应变红。→ Task 1 跑全量确认。

---

### Task 1: 扩展 `check_texts` + 新测试 + 修既有测试

**Files:**
- Modify: `crates/hengc/src/checks/mod.rs`（`check_texts`）
- Create: `crates/hengc/tests/lsp_program_checks.rs`
- Modify（如有需要）：`crates/hengc/tests/lsp_project.rs`、`crates/hengc/tests/lsp_project_e2e.rs`

**Interfaces:**
- Consumes: `checks::function::{check_function_purity, check_loops, check_function_program}`、`checks::service::check_service`、`checks::modules::{check_modules, ModuleUnit}`、`hir::build_hir`
- Produces: `check_texts` 的新行为（签名不变）

`check_texts` 改动（写死）：

1. 循环里对每份 `(path, text)`：
   - 解析 `ast`；
   - `local` 追加 `function::check_function_purity(&ast, &mut local)` 与 `function::check_loops(&ast, &mut local)`（放在既有 `idempotency::check_idempotency` 之后）；
   - `owner` 映射追加：`ast.enums[].name`、`ast.functions[].name`、`ast.services[].name`、以及文件 stem（`path.file_stem()`，若为空跳过）；
   - 保存 `asts: Vec<(PathBuf, ProgramAst)>`（`ast.clone()`）；组装 `ModuleUnit { name: file_stem, imports: ast.imports.iter().map(|i| i.name.clone()).collect(), ast: ast.clone() }` 进 `units`。
2. 既有跨文件检查（types/state_cross/requires_class）保持。
3. 循环之后（程序级）：
   - 由 `asts` 构造合并 `HirProgram`：对每个 ast `build_hir`，extend 六个字段（`types/schemas/states/enums/rules/functions/services`）；
   - `let mut prog: Vec<Diagnostic> = Vec::new();`
     `prog.extend(service::check_service(&hir));`
     `prog.extend(function::check_function_program(&hir));`
     `prog.extend(modules::check_modules(&units));`
   - 对每条 `d`：`path = owner.get(&d.rule).cloned().unwrap_or_else(|| fallback.clone())`；`out.push((path, d))`。

- [ ] **Step 1: 写失败测试** `crates/hengc/tests/lsp_program_checks.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

use hengc::diagnostic::Diagnostic;
use hengc::lsp::rpc::Message;
use hengc::lsp::server::Server;

fn msg(method: &str, params: serde_json::Value) -> Message {
    Message { id: None, method: method.to_string(), params }
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn init(root: &Path) -> (Server, Vec<u8>) {
    let mut s = Server::new();
    let mut out: Vec<u8> = Vec::new();
    s.handle(
        &Message {
            id: Some(serde_json::json!(1)),
            method: "initialize".into(),
            params: serde_json::json!({"rootUri": format!("file://{}", root.display())}),
        },
        &mut out,
    );
    (s, out)
}

#[test]
fn missing_import_is_attributed_to_referencing_file() {
    let dir = tmp_dir("hengc-lsp-prog1");
    std::fs::write(dir.join("models.heng"), "pub type Qty = Int(min: 1);\n").unwrap();
    std::fs::write(
        dir.join("rules.heng"),
        "rule R(q: Qty) { impl @ai {} }\n",
    )
    .unwrap();
    let (s, _) = init(&dir);
    let diags = s.recheck();
    let rules_path = dir.join("rules.heng");
    assert!(
        diags
            .iter()
            .any(|(p, d)| *p == rules_path && d.code == "E803_MISSING_IMPORT"),
        "{:?}",
        diags
            .iter()
            .map(|(p, d)| (p.clone(), d.code, d.rule.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn impure_function_is_reported_by_lsp() {
    let dir = tmp_dir("hengc-lsp-prog2");
    let text = "function F(): Int { impl { let x = db.Sku.get(1); return 1; } }\n";
    std::fs::write(dir.join("f.heng"), text).unwrap();
    let (s, _) = init(&dir);
    let diags = s.recheck();
    let f_path = dir.join("f.heng");
    assert!(
        diags
            .iter()
            .any(|(p, d)| *p == f_path && d.code == "E701_IMPURE_FUNCTION"),
        "{:?}",
        diags
            .iter()
            .map(|(p, d)| (p.clone(), d.code, d.rule.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn unknown_service_rule_is_reported_by_lsp() {
    let dir = tmp_dir("hengc-lsp-prog3");
    std::fs::write(
        dir.join("s.heng"),
        "service S { route GET /a -> NoSuchRule; }\n",
    )
    .unwrap();
    let (s, _) = init(&dir);
    let diags = s.recheck();
    assert!(
        diags.iter().any(|(_, d)| d.code == "E604_UNKNOWN_RULE"),
        "{:?}",
        diags
            .iter()
            .map(|(p, d)| (p.clone(), d.code, d.rule.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn cli_and_lsp_agree_on_diagnostics() {
    let dir = tmp_dir("hengc-lsp-prog4");
    // 覆盖 E701（不纯 function）、E803（漏 import）、E604（未知 rule）
    std::fs::write(
        dir.join("models.heng"),
        "pub type Qty = Int(min: 1);\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("rules.heng"),
        "rule R(q: Qty) { impl @ai {} }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("fns.heng"),
        "function F(): Int { impl { let x = db.Sku.get(1); return 1; } }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("svc.heng"),
        "service S { route GET /a -> NoSuch; }\n",
    )
    .unwrap();

    let files: Vec<PathBuf> = ["models.heng", "rules.heng", "fns.heng", "svc.heng"]
        .iter()
        .map(|n| dir.join(n))
        .collect();
    let texts: Vec<(PathBuf, String)> = files
        .iter()
        .map(|p| (p.clone(), std::fs::read_to_string(p).unwrap()))
        .collect();
    let lsp: Vec<Diagnostic> = hengc::checks::check_texts(&texts)
        .into_iter()
        .map(|(_, d)| d)
        .collect();

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .current_dir(&root)
        .args(
            ["check", "--format", "json"]
                .iter()
                .map(|s| s.to_string())
                .chain(files.iter().map(|p| p.to_string_lossy().to_string()))
                .collect::<Vec<_>>(),
        )
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("CLI 输出可解析 JSON");
    let cli: Vec<String> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            format!(
                "{}|{}|{}",
                d["code"].as_str().unwrap_or(""),
                d["rule"].as_str().unwrap_or(""),
                d["line"].as_u64().unwrap_or(0)
            )
        })
        .collect();
    let mut lsp_keys: Vec<String> = lsp
        .iter()
        .map(|d| format!("{}|{}|{}", d.code, d.rule, d.line))
        .collect();
    let mut cli_keys = cli;
    lsp_keys.sort();
    cli_keys.sort();
    assert_eq!(lsp_keys, cli_keys);
}

#[test]
fn did_open_pushes_missing_import_diagnostic() {
    let dir = tmp_dir("hengc-lsp-prog5");
    std::fs::write(dir.join("models.heng"), "pub type Qty = Int(min: 1);\n").unwrap();
    let r_text = "rule R(q: Qty) { impl @ai {} }\n";
    std::fs::write(dir.join("rules.heng"), r_text).unwrap();
    let (mut s, mut out) = init(&dir);
    let uri = format!("file://{}/rules.heng", dir.display());
    s.handle(
        &msg(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {"uri": uri, "text": r_text}
            }),
        ),
        &mut out,
    );
    let pushed = String::from_utf8_lossy(&out);
    let last = pushed.lines().filter(|l| l.contains("publishDiagnostics")).last().unwrap_or("");
    let _ = last;
    assert!(
        pushed.contains("E803_MISSING_IMPORT") && pushed.contains("rules.heng"),
        "{}",
        pushed
    );
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p hengc --test lsp_program_checks`
Expected: FAIL —— `missing_import_is_attributed_to_referencing_file` / `impure_function_is_reported_by_lsp` / `unknown_service_rule_is_reported_by_lsp` / `cli_and_lsp_agree_on_diagnostics` 至少四个失败（`check_texts` 尚未跑三组程序级检查）。

- [ ] **Step 3: 实现 `check_texts` 扩展**

按上面的 Interfaces 与「写死」的 3 点改 `crates/hengc/src/checks/mod.rs`。注意：
- `fallback` 变量在既有代码里是 `files.first().map(|(p, _)| p.clone()).unwrap_or_default()`，程序级诊断复用它；
- `build_hir` 需要 `use crate::hir::HirProgram;`（按现有 import 风格写）；
- `ModuleUnit` 的 `ast` 字段需要 `ast.clone()`（不得移动走循环内的 `ast`，因为还要 `facts_of(&ast)`）。

- [ ] **Step 4: 跑新测试确认通过 + 跑全量套件**

Run: `cargo test -p hengc --test lsp_program_checks` → PASS（5 例）。
Run: `cargo test --workspace` → 若有既有 LSP 测试变红（预期 `lsp_project.rs` / `lsp_project_e2e.rs` 可能多出 `E802`/`E803`），逐个按语义修：给跨文件引用补 `pub` + `import`（或把测试文本改成同文件/更新断言保留原意），**不删断言**。记录改了哪些测试。

- [ ] **Step 5: 全量检查 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git add crates/hengc/src/checks/mod.rs crates/hengc/tests/lsp_program_checks.rs crates/hengc/tests/lsp_project.rs crates/hengc/tests/lsp_project_e2e.rs
git commit -m "feat: LSP 项目级检查接入 service/function/modules 三组检查"
```

---

### Task 2: 文档 + 验收

**Files:**
- Modify: `docs/guide.md`、`README.md`、`README.en.md`、`CHANGELOG.md`
- Modify: `docs/superpowers/specs/2026-12-23-lsp-program-checks-design.md`（追加「实施结果」）

**Interfaces:**
- Consumes: Task 1 的交付
- Produces: 文档同步 + 全链路验收

- [ ] **Step 1: `docs/guide.md` §10（双视图 / 变更影响 / LSP）**

补一段：LSP 的项目级诊断现在包含 service（`E602`–`E610`）/ function（`E701`–`E704`）/ module（`E801`–`E806`、`W120`）三类检查（`W110` 需要工程清单，LSP 不报）；诊断按名字归属到相关文件（未知 rule 的 `E604` 回退到第一个文件）。

- [ ] **Step 2: `README.md` / `README.en.md` / `CHANGELOG.md`**

- README LSP 能力行补「含 service/function/module 三类程序级检查」；路线图 M6 或 M4 行不改，新增一行 `M6 语言能力（第四刀）| LSP 接入三项程序级检查 | 已完成`（按实际写）。
- README.en 同步。
- CHANGELOG `[Unreleased]` Added 补一段：LSP 诊断接入 service/function/module 检查。

- [ ] **Step 3: 设计文档追加「实施结果」**

记录交付、改了哪些既有测试、执行台账里的裁定。

- [ ] **Step 4: 验证 + 提交**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash demo/run.sh
git add docs README.md README.en.md CHANGELOG.md
git commit -m "docs: 记录 LSP 三项程序级检查接入与实施结果"
```

---

## 收尾

- `cargo test --workspace` 全绿、`bash demo/run.sh` 跑通。
- 删除本计划的 SDD 工作区目录。
- 汇报：裁决、Deferred minors、下一步（泛型等）。
