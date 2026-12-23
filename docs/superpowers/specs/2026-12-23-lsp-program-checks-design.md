# 设计：把 service / function / modules 三项检查接进 LSP（`check_texts` 统一通道）

日期：2026-12-23
状态：待批准
关联：`docs/superpowers/specs/2026-12-23-service-and-project-model-design.md`、`2026-12-23-language-functions-and-loops-design.md`、`2026-12-23-language-modules-and-visibility-design.md`、`2026-12-23-language-qualified-access-design.md`

---

## 1. 意图与为什么

前四刀加了三组**程序级检查**，它们都只在 CLI 侧生效（`main.rs` 的 `run_check` 追加调用）：

| 检查 | 码 | 加在 |
|---|---|---|
| `service` 路由 ↔ rule / 参数 / 错误映射 | `E602`–`E610`、`W110` | `service::check_service_files`（CLI `run_check`） |
| `function` 纯度与循环控制 | `E701`–`E704` | `function::check_function_purity/check_loops`（CLI 每文件）+ `check_function_files` |
| 模块可见性 | `E801`–`E806`、`W120` | `modules::check_module_files`（CLI `run_check`） |

而 LSP 走的是另一条入口 `checks::check_texts`（`lsp/server.rs::recheck` → `publish`）——**它只跑单文件检查 + 旧的跨文件检查**（E101 / E201 / E5xx / E40x）。也就是说：编辑器里一个漏了 `import` 的文件、一个在 `function` 里写 `db.*` 的函数、一条指向不存在 rule 的路由，**全部显示为干净**；只有跑 `hengc check` 才发现。

护栏的价值在编辑闭环里最高——AI 边写边看诊断，是这个项目最初的赌注（overview 成功标准 1/3）。所以这一刀把三组检查搬进 `check_texts`，让 LSP 与 CLI 结论一致。

---

## 2. 目标 / 非目标 / 反目标

### 目标

1. `checks::check_texts` 与 `hengc check` 对同一组文件给出**一致的诊断集合**：
   - 单文件部分：在 `local` 里追加 `function::check_function_purity` + `function::check_loops`；
   - 程序级部分：合并 HIR 上调 `service::check_service`、`function::check_function_program`，以及 `modules::check_modules`（把每份文本按文件名 stem 组装成 `ModuleUnit`）。
2. **诊断归属到正确的文件**：`check_texts` 的 owner 映射（`名字 → 路径`）扩展：加 enums、functions、services 名、以及**模块 stem**（= 文件 stem）。这样 `E701`–`E704`（rule 字段是 function/rule 名）、`E801`–`E806`/`W120`（rule 字段是引用方模块名 = 文件 stem）、`E602`–`E610`（rule 字段是 route 的 rule 名）都能落到对应文件。
3. 一致性测试：同一组多文件 fixture，**CLI（`hengc check --format json`）** 与 **`check_texts`** 的诊断集合（`code|rule|line`）排序后相等。
4. LSP 端到端：`didOpen` 后 `publishDiagnostics` 里能看到 `E803` / `E701` / `E604`。
5. 既有 LSP 多文件测试如有变红，按语义升级（给跨文件引用加 `pub` + `import`，或改期望）。

### 非目标（本刀不做）

- 补全 / 跳转 / 悬停对 function、module 名的支持（只做诊断）。
- `W110_SERVICE_ENTRY_IS_DEMO`：它依赖工程的 `entry` 模式，LSP 没有 `heng.toml` 上下文 → `check_service` 用 `EntryMode::Auto`，LSP 里 W110 不出现（CLI 项目模式仍有）。
- 未知 rule 名的 service 诊断（`E604`）的精确归属：`Diagnostic` 没有"引用方文件"字段，此时只能回退到第一个文件（与既有 `diagnostics_match_cli_for_project` 的规则一致）。
- CLI 侧行为改动（本就已接入）。
- 更细粒度的"改一个文件只重算受影响文件"（LSP 现在全量 recheck，够用）。

### 反目标（出现即算失败）

- LSP 与 CLI 对同一组文件结论不一致（一个报一个不报）。
- 新检查的诊断落到无关文件（例如 `E803` 落到模型文件而不是漏 import 的引用文件）。
- 既有 LSP 测试因归属错乱而只能删掉断言来"修好"。

---

## 3. 方案比较（选型记录）

### 方案 1（选中）：在 `checks::check_texts` 内部扩展（LSP 与 CLI 共用同一个库入口）

- **好处**：`check_texts` 是 LSP 的唯一项目级入口，改一处即可；程序级检查直接复用现有三个模块（它们都是纯函数，输入全是已解析的 AST / HIR / ModuleUnit）；CLI 侧不动，用一致性测试锁住两边等价。
- **代价**：`check_texts` 里要维护一份 `astrepo: Vec<(PathBuf, ProgramAst)>` 与 `ModuleUnit` 组装；owner 映射要补全。

### 方案 2：把三组检查统一塞进 `checks::check_files_with_stats`（CLI 增量通道）

- **好处**：CLI 也少三处手动追加。
- **代价**：它按文件走缓存（命中不解析），程序级检查需要全部文本 → 会打破缓存路径；且 `entry` 模式的 W110 需要额外参数。**不选。**

### 方案 3：LSP 侧单独再实现一份

- **好处**：无。
- **代价**：两份逻辑必然漂移。**不选。**

**选型结论**：方案 1。

---

## 4. 设计

### 4.1 `check_texts` 的新流程

```rust
pub fn check_texts(files: &[(PathBuf, String)]) -> Vec<(PathBuf, Diagnostic)> {
    let mut out = Vec::new();
    let mut facts = Vec::new();
    let mut owner: HashMap<String, PathBuf> = HashMap::new();
    let mut asts: Vec<(PathBuf, ProgramAst)> = Vec::new();
    let mut units: Vec<ModuleUnit> = Vec::new();

    for (path, text) in files {
        let ast = parse(text);
        let mut local = Vec::new();
        /* 既有 5 项 local 检查 */ 
        local.extend(function::check_function_purity(&ast));  // 新增
        local.extend(function::check_loops(&ast));            // 新增
        /* push (path, d) */

        // owner 映射扩展：types / states / schemas / rules（既有）+ enums / functions / services 名 / 文件 stem
        // 组装 ModuleUnit { name: file_stem(path), imports: ast.imports 的 name 列表, ast: ast.clone() }

        facts.push(facts_of(&ast));
        asts.push((path.clone(), ast));
    }

    // 既有跨文件检查（E101 / E503 / E404 等）
    /* ... */

    // ---- 程序级检查（新增）----
    let mut hir = HirProgram::default();
    for (_, ast) in &asts { let h = build_hir(ast); hir.extend(h); }   // extend: types/schemas/states/enums/rules/functions/services
    let mut prog: Vec<Diagnostic> = Vec::new();
    prog.extend(service::check_service(&hir));            // E602–E610（EntryMode::Auto → 无 W110）
    prog.extend(function::check_function_program(&hir));  // E702
    prog.extend(modules::check_modules(&units));          // E801–E806 / W120
    for d in prog {
        let path = owner.get(&d.rule).cloned().unwrap_or_else(|| fallback.clone());
        out.push((path, d));
    }
    out
}
```

归属细节：

- `modules::check_modules` 的诊断 `rule` 字段 = **引用方模块名**（= 引用方文件 stem）→ owner 里 `stem → path` 命中。
- `function` 的诊断 `rule` = function 名 → owner 命中（function 所在文件）。
- `service` 的诊断 `rule` = route 的 rule 名（`E604` 不存在时 miss → fallback 第一个文件，已知限制）；`W110`/`service` 名 → owner 加 service 名也命中。
- 既有 `owner` 里再补 `enums`（`E607` 之类按枚举名归属的场景以后会用到）。

### 4.2 对既有测试的影响（预先判断，实施时核实）

- `lsp_project.rs::project_index_sees_other_files`：b.heng 声明 `state S`（非 pub），a.heng 无 import 引用 `S.Nope` → 仍会有 `E101`（测试只断言 contains E101）→ 通过；但会多出 `E802`/`E803`（断言不排斥）。
- `lsp_project.rs::project_index_reports_unknown_type_across_files`：t.heng 的 `Qty` 与 r.heng 的 `MissingType` → `E503` 仍在；r.heng 的 `MissingType` 不命中全局表 → 不产生 E8xx。通过。
- `lsp_project.rs::diagnostics_match_cli_for_project`：它比对的是 `check_texts` 与 **`hengc::checks::check_files`**（库函数，非 CLI main），单文件 a.heng、无模块/函数/service 语法 → 新检查零诊断 → 相等。
- `lsp_project_e2e.rs`：a.heng `type Qty`（非 pub）、b.heng `rule R(q: Qty)` 无 import → `didOpen b` 时首条推送会新增 `E802_PRIVATE_ACCESS`（**这会让 `first.contains("E503")` 那类断言仍然通过吗？**——它断言 `!contains("E503")`，E802 不是 E503，通过；后续断言 E503 出现仍然出现）。但需在实施时逐个跑过确认，若某断言写"干净/无诊断"，按语义补 `pub` + `import`。
- `lsp_features.rs` / `lsp_e2e.rs` / `lsp_rpc.rs` / `lsp_server.rs` 多为单文件不动。

### 4.3 验收（测试）

1. **`tests/lsp_program_checks.rs`**（新）：
   - 缺 import：`models.heng`（`pub type Qty = Int(min: 1);`）+ `rules.heng`（`rule R(q: Qty) { impl @ai {} }`）→ 服务端 `recheck()` 里 `rules.heng` 的路径上出现 `E803_MISSING_IMPORT`（Review Focus：**归属到引用方**）。
   - 不纯 function：单文件 `function F(): Int { impl { let x = db.Sku.get(1); return 1; } }` → 该文件出现 `E701_IMPURE_FUNCTION`。
   - service 指向不存在的 rule：单文件 `service S { route GET /a -> NoSuch; }` → 出现 `E604_UNKNOWN_RULE`（允许落在 fallback 文件）。
   - **CLI ↔ LSP 一致性**：临时目录放三个文件（覆盖 E701、E803、E604），
     `check_texts` 结果与 CLI `hengc check --format json <files...>` 的 `diagnostics` 比较 `code|rule|line` 排序集合相等。
2. **LSP e2e**：扩展或新增 `tests/lsp_program_checks_e2e.rs`（或复用 `lsp_project_e2e` 的 Client 启动方式）——`didOpen` 一个缺 import 的文件后，收到的 `publishDiagnostics` 含 `E803`。
3. 既有测试全绿（若变红按语义升级）。
4. `cargo fmt/clippy/test --workspace` 全绿；`bash demo/run.sh` 跑通。

### 4.4 文档

- `docs/guide.md` §10（双视图 / LSP）：说明 LSP 诊断已包含 service / function / module 三类检查；限制处写明 W110 需要工程清单（LSP 不报）。
- `CHANGELOG.md` `[Unreleased]` Added：LSP 诊断接入三类程序级检查。
- `README.md` / `README.en.md` LSP 能力行补一句。
- 设计文档末尾追加「实施结果」。

---

## 5. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 既有 LSP 测试因新增诊断变红 | 交付拖住 | 实施时逐条跑过；若是"应该干净"的断言，按语义给跨文件引用补 `pub` + `import`；若是"应报 X"的断言且 X 仍在，不改 |
| `E604` 之类 rule 字段是未知名字 → 归属到 fallback | 诊断出现在意料之外的文件 | 文档写明；`lsp_program_checks.rs` 断言"某个文件里出现 E604"而不是"精确文件" |
| `check_texts` 与 CLI 双份入口将来漂移 | 结论不一致 | 一致性测试锁住（code|rule|line 集合相等） |
| `check_texts` 每文件多解析一次（facts + hir + unit） | LSP 稍慢 | 复用同一份 `ProgramAst` 克隆（`facts_of` / `build_hir` 都是只读引用，`ModuleUnit.ast` 需 clone 一次）；规模是百行级项目，可接受 |

---

## 6. 规格正确性检查（自查）

**由我拍定（工程判断，可推翻）**：

- 在 `check_texts` 内扩展（方案 1），CLI 侧不动，用一致性测试锁等价。
- owner 映射加 enums / functions / services 名 / 文件 stem。
- LSP 里 `check_service` 用 `EntryMode::Auto`（W110 不出现），文档写明。
- 只做诊断，不做补全/悬停/跳转的 function/module 支持。
- `E604` 未知 rule 的归属回退到第一个文件。

**需要你拍板**：无（不同意哪条直接说，否则回「继续」我写实施计划并开工）。

---

## 7. 实施结果（2026-12-23）

LSP 三项程序级检查接入已落地（计划：`docs/superpowers/plans/2026-12-23-lsp-program-checks.md`）。

**交付**：

- `checks::check_texts` 扩展：循环内补 `function::check_function_purity` / `check_loops`（A 阶段第一刀时已在 CLI 与 check_texts 两处并存），owner 映射扩到 enums / functions / services 名 / **文件 stem**，并收集 `asts` 与 `ModuleUnit`；循环后在合并 HIR 上跑 `service::check_service`（EntryMode::Auto）、`function::check_function_program`、`modules::check_modules`，按 owner 归属（未知 rule 的 `E604` 回退到第一个文件）。
- 新增 `tests/lsp_program_checks.rs`（5 例）：`E803` 归属到引用方文件、`E701`、`E604`、**CLI ↔ LSP 一致性**（`code|rule|line` 集合相等，覆盖 E701 + E803 + E604）、`didOpen` 推送 `E803`。
- 既有 LSP 测试全部保持绿色（无需升级：`lsp_project.rs` / `lsp_project_e2e.rs` 的断言本来就不排斥新增的 E802/E803，`diagnostics_match_cli_for_project` 比对的是库函数 `check_files`，单文件无模块语法 → 零新诊断）。
- 文档：`guide.md` §10.3 补三类检查与归属/限制约定；README（中英）、CHANGELOG 同步。

**与设计的偏差**：无实质偏差（未新增诊断码，`ALL_CODES` 保持 37；只做诊断，不做 function/module 的补全/跳转/悬停）。

**已知限制**：`W110` 在 LSP 不报；`E604` 的归属回退到第一个文件；补全/跳转/悬停不覆盖 function 与模块名。
