# 设计：A 阶段第二刀 —— 模块与可见性（`import` / `pub`）

日期：2026-12-23
状态：待批准
关联：`docs/design/overview.md` §3.9 D9（模块与文件组织）、`docs/design/spec-v0.1.md`

---

## 1. 意图与为什么

今天一个 Heng 项目的多个 `.heng` 文件共享**同一套全局声明空间**：`demo/orders` 的 `models.heng` 里声明的 `OrderId`、`OrderStatus`，`rules.heng` 与 `service.heng` 不用声明任何东西就能直接用；反过来，任何文件里的任何声明也都暴露给所有文件。

这带来三个问题（越写越大时越明显）：

1. **没有边界**：我改一个文件时，无法知道谁会受影响、哪些名字是我的依赖；两个人/AI 各写一个文件时，重名直接冲突。
2. **代价零**：没有"导出"这个动作，也就没有"这个类型是对外契约、那个是实现细节"的区分。
3. **依赖关系不可追踪**：`impact` 只能靠名字猜；文件顺序（`[sources].files`）变成隐式依赖。

模块化的最小可用形态：**文件 = 模块，`pub` 标记导出，`import` 显式声明依赖**。这与 Heng 的一贯气质一致——依赖也是契约。

---

## 2. 目标 / 非目标 / 反目标

### 目标

1. **一个 `.heng` 文件 = 一个模块**；模块名 = 文件名去扩展名（`src/models.heng` → `models`）。
2. **`pub` 前缀**导出顶层声明：`type` / `schema`（块内全部实体）/ `state` / `enum` / `rule` / `function`。
3. **`import <模块>;`** 把该模块的 `pub` 声明引入当前文件的未限定命名空间。**只支持未限定导入**。
4. 静态检查 `E801`–`E805` 与 `W120`（见 §4），`hengc check` 与 `hengc build` 闸门都拦截。
5. 现有 `demo/orders` 与多文件测试同步升级（加 `pub` / `import`），`demo/run.sh` 跑通。

### 非目标（本刀不做）

- `as` 别名与限定访问（`m.Sku`）、选择性导入（`import m::{A, B};`）—— 语法与解析的复杂度留给以后。
- 嵌套 `mod` 块（一个文件多个模块）、包管理器、跨项目依赖。
- 修改既有的 `E101` / `E201` / `E5xx` 检查逻辑（新检查是**独立**模块）。
- LSP 的模块诊断（与 `service` / `function` 检查现状一致：LSP 暂不跑它们）。
- `pub` 对 `service` 块（`service` 不被跨文件引用；它是**消费方**——要 `import` rule 所在模块）。

### 反目标（出现即算失败）

- 必须显式才能用：不允许"没写 `import` 也能跨模块用"的隐式兜底。
- 检查结果依赖文件顺序（`[sources].files` 的先后）：模块解析必须与顺序无关。
- 为了模块化推翻既有检查的错误码语义（`E503_UNDECLARED_NAME` 仍是"名字根本不存在"）。

---

## 3. 方案比较（选型记录）

### 方案 1（选中）：文件即模块 + `pub` + 未限定 `import`，独立检查模块 `checks/modules.rs`

- **好处**：不碰既有检查器（`types.rs` / `state.rs` / `service.rs` / `function.rs` 照旧在合并视图上跑）；新检查在一个独立模块里做"名字可见性"判定；语法最小（`pub` 前缀 + `import x;`）；缓存/增量不受影响（模块检查与 `service` / `function` 检查一样，在主流程对全量文件跑一次）。
- **代价**：检查是"两套视角并存"——既有检查仍把全部声明当存在（报 `E503` 之类），新检查负责报"存在但不可见"（`E802` / `E803`）；两份逻辑要各写一遍名字收集。

### 方案 2：把既有检查器全部改成「按模块可见性」的（facts 加 `module` / `is_pub` / `imports`）

- **好处**：一个名字解析模型，没有并存视角。
- **代价**：触及 `facts.rs`（+ enums/functions 也要进事实表）、`cache.rs` 的 `CACHE_VERSION` 要升、`types.rs` / `state.rs` / `requires_class` / `service.rs` / `function.rs` 全要改；工作量是本刀的数倍。

### 方案 3：只做 `pub` 可见性，不做 `import`（跨文件引用 `pub` 声明无需声明依赖）

- **好处**：改动最小（只需收集引用点 + 检查私有访问）。
- **代价**：依赖关系仍然不可见，等于没解决"我依赖谁"的一半问题。**不选。**

**选型结论**：方案 1。它在"把边界立起来"与"不推翻既有检查"之间取了可交付的一刀。

---

## 4. 设计

### 4.1 语法

```heng
// models.heng
pub type SkuId = Id<Sku>;
pub type Quantity = Int(min: 1);
pub enum OrderError { OutOfStock; NotFound; }
pub state OrderStatus { Draft; Placed; Cancelled; transitions { Draft -> Placed; } }
pub schema { Sku { id: SkuId; available_qty: Int; } }
```

```heng
// rules.heng
import models;

pub rule PlaceOrder(order_id: OrderId, ...): Result<OrderStatus, OrderError> { ... }
```

```heng
// service.heng
import models;
import rules;

service Orders {
  route POST /orders/{order_id}/items -> PlaceOrder { ... }
}
```

约定：

- `import <模块名>;` 只写在文件顶层；建议放在最前，但语法上**任意顶层位置**都接受（收集与顺序无关）。
- `pub` 是声明前缀，可出现在 `type` / `enum` / `state` / `schema` / `rule` / `function` 之前。
- `pub schema { ... }` 导出该块里的**全部**实体（不提供逐实体 `pub`）。
- 不支持 `pub import` 之类的组合（`import` 不是声明导出）。
- 同一个模块被 `import` 两次 → `E805`（同一条 import 重复写两遍；模块名本身也唯一）。

### 4.2 模块名解析

- 模块名 = 文件名的 stem（去 `.heng`）。`heng.toml` 的 `[sources].files` 与"直接传多个文件"两种模式一致。
- 两个不同文件 stem 相同（如 `src/a/models.heng` 与 `src/b/models.heng`）→ `E805_DUPLICATE_MODULE`。
- `import x;` 找不到 stem 为 `x` 的文件 → `E801_UNKNOWN_MODULE`。
- 安装（install）顺序无关：所有模块先入表，再做可见性判定。

### 4.3 可见性规则

对每个模块 `M`、每个引用到的全局名字 `N`：

| 情况 | 结果 |
|---|---|
| `N` 声明在 `M` 里 | 合法（本地声明无需 `pub`） |
| `N` 声明在模块 `X`（`X ≠ M`），`X` 导出 `N`（`pub`），且 `M` 有 `import X;` | 合法 |
| `N` 声明在 `X`，但 `X` 没导出 `N` | `E802_PRIVATE_ACCESS` |
| `N` 声明在 `X`，`X` 导出了 `N`，但 `M` 没有 `import X;` | `E803_MISSING_IMPORT` |
| `M` 未限定导入了两个都导出 `N` 的模块，或导入的 `N` 与本地声明同名 | `E804_IMPORT_CONFLICT` |
| `M` 的 `import X;` 找不到模块 `X` | `E801_UNKNOWN_MODULE` |
| `M` 导入了 `X` 但一个 `X` 的名字都没用 | `W120_UNUSED_IMPORT` |
| `N` 在任何模块里都没声明 | 既有检查负责（`E503` 等），本检查不报 |

**引用点**（本检查要收集的"用到的名字"）：

1. 类型文本里的基础名：`Option<X>` / `Result<X, Y>` / `List<X>` / `Id<X>`（递归展开），来源包括 `type` 别名目标、schema 字段类型、rule / function 的参数与返回类型、`let x: T` 的注解。
2. `Id<Entity>` 里的实体名（schema 实体）。
3. 表达式路径的**首段**（大写开头）：`OrderStatus.Placed`、`OrderError.NotFound`。
4. 单段调用名：`Doubled(...)`、`R()`（`fp` 已解析成 `Ident` 或单段 `Path`）。
5. `context` 绑定的实体名与 `db.<Entity>.<op>` 的实体名、`effects` 的 `db.<Entity>` 目标。
6. `service` 路由引用的 rule 名（`-> PlaceOrder`）。

### 4.4 检查实现（新模块 `checks/modules.rs`）

```rust
// crates/hengc/src/checks/modules.rs
pub struct ModuleUnit {
    pub name: String,               // 文件 stem
    pub imports: Vec<String>,       // `import x;` 的模块名（按出现顺序）
    pub ast: ProgramAst,
}

/// 纯函数：对一组模块做可见性检查（便于单测）。
pub fn check_modules(units: &[ModuleUnit]) -> Vec<Diagnostic>;

/// 读一组 `.heng` 文件 → 模块单元 → 检查。
/// 没有 `import` 也没有 `pub` 时直接返回空（快速路径）。
pub fn check_module_files(files: &[std::path::PathBuf]) -> Vec<Diagnostic>;
```

- **快速路径**：所有文件都不含 `pub` 与 `import` 关键字 → 直接返回空诊断（避免对大项目做无谓解析；同时也让既有不涉及模块的测试零成本通过）。
- `check_module_files` 用 `checks::merged_hir_of_files` 同样的读文件方式；错误归属：`rule` 字段填「引用方模块名」（`E801` 填导入方模块名；`E805` 填后者）。
- 接入：`main.rs` 的 `run_check` 追加 `hengc::checks::function::check_function_files` 之后调 `check_module_files`；`run_build` 的闸门同样追加。**不**接入 `checks::check_ast` / `check_texts`（LSP 暂不带）。

### 4.5 新诊断码（E8xx 段）

| 码 | 级别 | 触发条件 | 纠正方向 |
|---|---|---|---|
| `E801_UNKNOWN_MODULE` | ERROR | `import <模块>;` 找不到同名文件 | 改正模块名或把文件加入 `[sources].files` |
| `E802_PRIVATE_ACCESS` | ERROR | 引用了别模块里没有 `pub` 的声明 | 给声明加 `pub`，或改成本模块内的实现 |
| `E803_MISSING_IMPORT` | ERROR | 用到了别模块导出的名字，但本文件没 `import` 那个模块 | 在文件顶部加 `import <模块>;` |
| `E804_IMPORT_CONFLICT` | ERROR | 两个被导入模块导出同名名字，或与本地声明同名 | 只导入一个，或改名 |
| `E805_DUPLICATE_MODULE` | ERROR | 两个文件 stem 相同，或同一模块被 import 两次 | 去掉同名文件 / 删掉重复 import |
| `W120_UNUSED_IMPORT` | WARN | 导入了模块但没用到它的任何名字 | 删掉该 import |

`ALL_CODES` 从 30 → **36**（同步长度断言与 `docs/design/spec-v0.1.md` 诊断表，`tests/spec_sync.rs` 锁定两者相等）。

### 4.6 兼容性

**直接强制**（不做"旧项目兼容开关"）：

- `demo/orders`：`models.heng` 的类型 / 枚举 / 状态 / 实体加 `pub`；`rules.heng` 加 `import models;` 且 rule 都 `pub`；`service.heng` 加 `import models;` `import rules;`。
- 受影响的测试同步升级（加 `pub` / `import`，或把断言改为"现在会报 E8xx"）。
- 单文件 examples 不受影响（无跨文件引用）。
- 若某测试比较"增量 vs 全量一致"，新检查是同一 pass 对全量文件跑的，两边都会看到同样结果。

### 4.7 验收（测试）

1. **解析**（`tests/module_parse.rs`）：`pub type` / `pub enum` / `pub state` / `pub schema` / `pub rule` / `pub function` 的 `is_pub` 落点；`import models;` 解析成 `imports`。
2. **检查**（`tests/module_check.rs`）：`E801`（未知模块）、`E802`（引用私有）、`E803`（漏 import）、`E804`（导入冲突 / 与本地同名）、`E805`（同名文件 / 重复 import）、`W120`（未使用 import）；干净用例（本地用不 pub、跨模块 pub + import 正确、service 引用 pub rule）零诊断；快速路径（无 pub/import）零诊断不解析。
3. **CLI**：`hengc check --project demo/orders/heng.toml` 零诊断；临时目录里漏 `import` 的工程 `hengc check` 报 `E803`、`hengc build` 退出码 1。
4. **回归**：`cargo fmt/clippy/test --workspace` 全绿；`bash demo/run.sh` 跑通（订单服务那条 e2e 必须仍然通过）。

### 4.8 文档

`docs/guide.md`：语言速查加 `pub` / `import` 小节；诊断码表补 6 行；限制节更新（保留"没有 `as` 别名 / 选择性导入 / 嵌套 mod"）。`README.md` / `README.en.md` 能力与路线图加一行。`CHANGELOG.md` Unreleased 补一段（含"多文件项目现在需要 `pub` + `import`"这一破坏性变更）。

---

## 5. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 本地变量 / 参数与全局名字同名被误报 | 干净代码报 E802/E803 | 只检查「全局声明表里存在的名字」，且路径只取大写首段（解析器约定）；局部变量小写开头天然避开 |
| `let x: T` 的类型注解没被收集 → 漏报 | 私有类型从注解读到却放行 | 引用收集遍历 `Stmt::Let { ty: Some }`；测试里放一条该类漏报用例 |
| 两个文件 stem 同名却都是"自己的项目"（不同目录） | 合法结构被 E805 拦 | 文档写明"stem 即模块名"；要区分目录只能改名（目录式模块是以后的事） |
| 既有测试大面积变红 | 交付被拖住 | 升级步骤按测试逐个改；同一 pass 保证增量/全量一致；跑全量 `cargo test --workspace` 与 `demo/run.sh` |
| `db.<Entity>` 的实体名被误当成"函数/类型引用" | 正常 rule 报 E802 | 实体名单独归类（schema 实体），按同名规则判定；`demo/orders` 的 rule 都 `import models;` 即合法 |

---

## 6. 规格正确性检查（自查）

**由我拍定（工程判断，可推翻）**：

- 文件 = 模块，模块名 = 文件名 stem；不做目录嵌套模块。
- 只支持未限定 `import <模块>;`；`as` 别名、选择性导入、限定访问全部留待以后。
- `pub schema { ... }` 导出整块实体（不逐实体 `pub`）。
- 检查做成独立模块（方案 1），既有检查器不动；快速路径（无 `pub`/`import`）不解析。
- 直接强制，不做兼容开关；`demo/orders` 与测试同步升级。
- 诊断码 `E801`–`E805` + `W120`。

**需要你拍板的（若不回复按上面执行）**：是否接受「**直接强制**：从这一版起多文件项目必须 `pub` + `import`（`demo/orders` 与既有测试由我同步升级），不提供"旧项目兼容开关"」。

---

## 7. 实施结果（2026-12-23）

A 阶段第二刀已落地，4 个任务完成（计划：`docs/superpowers/plans/2026-12-23-language-modules-and-visibility.md`）。

**交付**：

- `pub` 前缀与 `import` 语句（AST / parser）：`ProgramAst.imports`、6 个声明节点的 `is_pub`。
- `checks/modules.rs`：模块表（文件 stem）+ 引用收集（类型文本、`Id<Entity>`、路径首段、单段调用名、`db.<Entity>` 与 context/effects 实体、service 路由的 rule 与绑定类型、`let x: T` 注解）+ 可见性判定，产出 `E801`–`E805` / `W120`。
- `hengc check` 与 `hengc build` 闸门都接入；`ALL_CODES` 30 → 36；`docs/design/spec-v0.1.md` 诊断表同步。
- `demo/orders` 升级：`models.heng` 全量 `pub`，`rules.heng` 加 `import models;` + `pub rule`，`service.heng` 加 `import models;` / `import rules;`。
- 文档：`guide.md` 新增「3.8 模块与可见性」、诊断码表 +6；README（中英）与 CHANGELOG（Breaking 小节）同步。

**与设计的偏差**（记录在执行台账）：

1. **移除快速路径**：设计里写的「无 `pub`/`import` 就返回空」与「直接强制」矛盾——没有模块语法的多文件项目会被静默放行。现在无条件检查；单文件本地声明仍然零诊断。
2. `E802` 文案带上声明种类与声明行号（`名字 'Qty'（type，声明于模块 'models' 第 3 行）没有 pub…`）。
3. `demo/orders` 的升级在 Task 2 内完成（而不是 Task 3）；Task 3 收敛为 CLI 回归用例。

**已知限制**：契约文本（`requires` / `ensures` / `checks`）里的名字不纳入模块可见性检查；不支持 `as` 别名 / 限定访问 / 选择性导入 / 嵌套 `mod`；模块名 = 文件名 stem（不同目录同名会撞 `E805`）。
