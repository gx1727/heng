# 设计：A 阶段第三刀 —— `import … as` 别名与限定访问（`m.Sku`）

日期：2026-12-23
状态：待批准
关联：`docs/design/overview.md` §3.9 D9（模块与文件组织）、`docs/superpowers/specs/2026-12-23-language-modules-and-visibility-design.md`

---

## 1. 意图与为什么

上一刀把文件变成了模块，但只支持**未限定 `import <模块>;`**：导入就是把对方所有 `pub` 名字倒进当前文件的命名空间。这留下两个洞：

1. **撞名无解**：两个模块都导出 `Qty` 或 `OrderStatus`，一个文件想同时用它们——现在只能 `E804_IMPORT_CONFLICT` 报错，没有任何绕开的写法。
2. **依赖意图不清**：看到 `import models;` 无法判断你想用它的 `Sku` 还是 `Qty`；名字来自哪里全靠读代码。

最小补齐：**`import models as m;`** —— 命名空间式导入，只能通过 `m.Sku` / `m.Qty` / `m.OrderStatus.Placed` / `m.Doubled(...)` 访问，不往未限定命名空间里放任何东西。这也顺手给出了"限定即消歧"的语义：限定引用永远不会冲突。

---

## 2. 目标 / 非目标 / 反目标

### 目标

1. **`import <模块> as <别名>;`** 语法；别名是命名空间式导入（不引入未限定名字）。
2. **限定访问**在所有出现名字的位置可用：
   - 类型位置：`m.Qty`、`Option<m.Qty>`、`Id<m.Sku>`、`Result<m.OrderStatus, m.OrderError>`、`let x: m.Qty`、service 绑定的类型；
   - 表达式位置：`m.OrderStatus.Placed`、`Err(m.OrderError.NotFound)`、`m.Doubled(x)`、`transition(cur, m.OrderStatus.Placed, …)`；
   - `service` 路由：`route … -> m.PlaceOrder;`。
3. **`import <模块>;` 的语义不变**：仍然引入未限定名字；**同时**也允许用它限定访问（`models.Sku`）。即：
   - `import models;` → `Sku` 与 `models.Sku` 都可用；
   - `import models as m;` → 只有 `m.Sku` 可用（`Sku` 本身不可见 → `E803`）。
4. 新诊断 **`E806_UNKNOWN_QUALIFIER`**（限定前缀不是本文件 import 的模块/别名）；`E801`–`E805` / `W120` 语义保持，并适配限定引用（可消歧，不再报 E804）。
5. 编译器内部**归一化**：下游的检查器与 codegen 不用知道别名存在（见 §4.4）。

### 非目标（本刀不做）

- 选择性导入 `import m::{A, B};`、重命名 `import m::{A as B};`。
- 嵌套 `mod`、包管理、跨项目依赖。
- 别名与模块名同时存在时的冲突细化（`import m as x; import n as x;` 同名别名 → 复用 `E804` 或 `E805`？见 §4.3：按 `E805_DUPLICATE_MODULE` 处理改为新解释——见下）。
- 类型推断 / 泛型 / trait / 闭包。

### 反目标（出现即算失败）

- `import models as m;` 后还能不写 `m.` 直接用 `Sku`（那就不是命名空间导入）。
- 限定引用还能撞名（`m.Qty` 与 `n.Qty` 同时在场必须都合法）。
- 改动既有 `E101`/`E201`/`E5xx` 检查器的语义（归一化让它们照旧工作）。

---

## 3. 方案比较（选型记录）

### 方案 1（选中）：前端保留限定名，**在 HIR / 事实表边界归一化**（剥掉前缀）

- **好处**：模块检查（跑在 AST 上）能看到限定前缀，做"前缀是否为已导入别名 / 声明是否 pub"的判定；一旦进入 HIR / facts，所有类型串与表达式路径都变回普通名字（`m.Qty` → `Qty`，`m.OrderStatus.Placed` → `OrderStatus.Placed`，`m.Doubled(x)` → `Doubled(x)`），`rust_type_name`、`interval_of`、`types.rs`、codegen、spectest 全部零改动。
- **代价**：归一化要在 HIR 与 facts 两处做（同一套函数）；类型串的解析要支持点（`read_type_text` / `parse_type_ref` 里加 Dot 分支）；`checked` 的结论是"编译期语义靠 AST 层，生成期靠 HIR 层"。

### 方案 2：让所有下游检查/codegen 都学会看限定前缀

- **好处**：不用复制一份 AST。
- **代价**：`rust_type_name` / `interval_of` / `known_type` / `check_type_name` / `spectest` 等 ~15 处解析类型串的地方都要改；漏一处就是隐性 bug。**不选。**

### 方案 3：不做限定访问，只做"重命名导入"（`import models.{Qty as Money};`）

- **好处**：解决撞名。
- **代价**：语法更重（需要 brace 列表 + 别名语义）；撞名只是局部缓解，命名空间语义仍然缺失。**不选。**

**选型结论**：方案 1。

---

## 4. 设计

### 4.1 语法

```heng
import models;            // 未限定：Sku / Qty 可用，也可写 models.Sku
import rules as r;        // 命名空间式：只能用 r.PlaceOrder(...)

pub function Price(q: models.Qty): Int { … }        // 类型位置限定
pub function Shift(s: r.OrderStatus? ...)           // （示例）

rule Use(): Result<Int, Err> { impl {
    let s = m.OrderStatus.Placed;                    // 限定路径（3 段）
    return Err(m.OrderError.NotFound);               // 限定枚举变体
    let x = m.Doubled(3);                            // 限定调用
} }
```

`service` 块：`route POST /x -> r.PlaceOrder { body q: m.Quantity; }`。

解析规则：
- `import <模块> as <别名>;`（别名是 Ident；与关键字/模块名重名在检查期报错）。
- 别名的词法形态：小写开头标识符（`m`）。**限定访问的形态**：
  - 类型文本里允许 `ident . ident`（顶层与泛型实参内都允许）：`m.Qty`、`Option<m.Qty>`、`Id<m.Sku>`；
  - 表达式里 `m.Name`：解析器把 `m.X` 解析成 `Field{base: Ident(m), name: X}`、`m.F(...)` 解析成 `MethodCall{receiver: Ident(m), method: F}`（既有行为）；`m.A.B` 是嵌套 `Field`；
  - `service` 路由的 rule 名允许 `m.Rule`。

### 4.2 语义

- 别名集合 = 本文件 `import <模块> as <别名>;` 的别名 ∪ 本文件 `import <模块>;` 的模块名。
- 对限定引用 `q.X`：`q` 必须在本文件的别名集合里（否则 `E806_UNKNOWN_QUALIFIER`）；`q` 指向的模块必须导出 `X`（`X` 非 `pub` → `E802_PRIVATE_ACCESS`；`X` 在该模块里根本不存在 → 不再报 E8xx，交给既有名字检查 / Rust 编译器）。
- 对未限定引用 `X`：只对 `import <模块>;`（非 `as`）引入的模块生效；`import models as m;` **不**引入未限定名 → 未限定写 `Sku` 报 `E803_MISSING_IMPORT`（提示可用 `import models;` 或写 `m.Sku`）。
- `E804_IMPORT_CONFLICT` 只在**未限定**引用时出现；限定引用天然消歧。
- `W120_UNUSED_IMPORT`：限定用法也算"用过"。

### 4.3 新诊断码（E8xx 段续）

| 码 | 级别 | 触发条件 | 纠正方向 |
|---|---|---|---|
| `E806_UNKNOWN_QUALIFIER` | ERROR | `q.X` 的前缀 `q` 不是本文件 import 的模块名或别名 | 在文件顶部补 `import <模块>;` 或 `import <模块> as q;`，或改正前缀 |

另外把 **`E805_DUPLICATE_MODULE`** 的触发条件扩展到「两个 import 用了同一个别名 / 别名与模块名撞名」（文案里已有"被 import 了两次"，改成"别名冲突"文案或将别名冲突归到 E805 的同类文案）。`ALL_CODES` 36 → **37**；`spec-v0.1.md` 诊断表同步。

### 4.4 归一化（实现核心）

新增 `crates/hengc/src/normalize.rs`：

```rust
/// 剥掉类型文本里的模块限定前缀：`m.Qty` → `Qty`、`Option<m.Qty>` → `Option<Qty>`。
pub fn strip_type_qualifiers(text: &str, qualifiers: &HashSet<String>) -> String;

/// 剥掉语句里表达式的模块限定：
///   `m.OrderStatus.Placed` → `Path{["OrderStatus","Placed"]}`
///   `m.OrderError.NotFound` → `Path{["OrderError","NotFound"]}`
///   `m.Doubled(x)` → `Call{callee: Ident("Doubled")}`
///   `m.X`（单段）→ `Ident("X")`?（作为值无意义，保持 Field 或按 Path 处理——实现时统一成 `Path{["X"]}`/`Ident("X")`）
pub fn strip_expr_qualifiers(stmts: &mut Vec<Stmt>, qualifiers: &HashSet<String>);

/// 对一条表达式做上述变换（供质询型检查复用）。
pub fn strip_expr_qualifier(expr: &mut Expr, qualifiers: &HashSet<String>);
```

调用点：
- `hir::build_hir`：构造 `HirProgram` 前，对 `ast` 的克隆做归一化（类型串的每一处 + 每个 rule / function 的 `impl_body`）；`HirFunction` / `HirRule` 的 `params` / `return_type` / `context` / `effects` 一并处理。
- `facts::facts_of`：同样归一化类型串（`schema` 字段、rule 参数、`type` 别名目标）——`types.rs` / `requires_class` / `interval_of` 因此零改动。
- `analysis::rule_param_intervals`（`contract` 命令直接读 AST）→ 在 `main.rs` 的 `run_contract` 前对 AST 做归一化（或在 `rule_param_intervals` 内部剥限定）。
- **AST 本身保持限定名**（模块检查要它）。

### 4.5 检查适配（`checks/modules.rs`）

- 引用收集产出 `RefSite { qualifier: Option<String>, name: String, line: usize }`：
  - 类型文本：新增解析"带点名字"的能力（`m.Qty` → qualifier=m name=Qty）；
  - 表达式：`Field{base: Ident(q), name: X}`（q 在别名集合里才认作限定；否则按普通字段访问忽略）、`MethodCall{receiver: Ident(q), method: F}`（同上）、嵌套 `Field{Field{Ident(q),A},B}`；
  - service 路由：`m.Rule`。
- 判定：
  - `qualifier = Some(q)`：`q` 不在别名集合（= import 的模块名 ∪ 别名）→ `E806`；否则查 `q` 指向模块里 `name` 的声明：非 pub → `E802`；pub → 合法（计入 W120 的"用过"）。不参与 E803/E804。
  - `qualifier = None`：沿用上一刀的逻辑，但只有**未限定导入**（`import models;`）提供未限定可见名字；`as` 导入不提供 → 未限定引用会走 `E803`。
- `imports` 结构升级：`ModuleUnit.imports: Vec<ImportBinding { module: String, alias: Option<String>, line: usize }>`（`ModuleUnit` 是测试可构造的公开结构，字段变更需要同步 `tests/module_check.rs` 的 `unit()` 辅助）。别名冲突（两个 import 的别名相同，或别名等于某模块名）→ `E805`。

### 4.6 生成与下游

归一化之后，`rust_type_name` / `interval_of` / `types.rs` / codegen / spectest 看到的就是普通名字——**零改动**（这正是选方案 1 的理由）。e2e 要证明：`import models as m;` 的项目能 `hengc build` 并跑出正确结果。

### 4.7 验收（测试）

1. **解析**（`tests/module_parse.rs` 追加）：`import models as m;` → `ImportDecl { name, alias: Some("m") }`；类型文本 `m.Qty` / `Option<m.Qty>` 解析进字符串。
2. **检查**（`tests/module_check.rs` 追加）：`as` 导入 + 限定引用合法（零诊断）；`as` 导入后未限定用 → `E803`；`q.X` 的 `q` 不是别名 → `E806`；`q.X` 的 `X` 非 pub → `E802`；两个模块同名导出用 `m.Qty` / `n.Qty` 限定访问 → 无 `E804`；`W120` 认限定用法；别名冲突 → `E805`。
3. **归一化单测**（`normalize.rs` 内 `#[cfg(test)]`）：`strip_type_qualifiers` 对 `m.Qty` / `Option<m.Qty>` / `Id<m.Sku>` / `Result<m.A, m.B>`；`strip_expr_qualifiers` 对 `m.OrderStatus.Placed` / `m.Doubled(x)` / `m.X` / 非限定不变。
4. **构建/运行**（`tests/module_build.rs` 或扩展 `function_e2e.rs`）：`import models as m;` 的项目调用 `m.Doubled(3)` 并返回结果、`m.Qty` 作为参数类型，`hengc build` 成功且输出正确。
5. **回归**：`cargo fmt/clippy/test --workspace` 全绿；`bash demo/run.sh` 跑通。

### 4.8 文档

`docs/guide.md`：3.8 节补 `as` 别名与限定访问（含语义表）；诊断码表补 `E806` 一行 + `E805` 文案更新；限制节去掉"没有 `as` 别名 / 限定访问"。
`README.md` / `README.en.md`：能力行加一句。`CHANGELOG.md` `[Unreleased]` 补 Added。
`demo/orders`：`service.heng` 改用 `import models as m;` 并写 `m.OrderId`（dogfood 限定访问）。

---

## 5. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| `read_type_text` / `parse_type_ref` 不认识点 → `m.Qty` 被读断 | 解析出残类型 | Task 1 先写解析测试（含 `Option<m.Qty>` / `Id<m.Sku>`）再改解析器 |
| 归一化漏了某一处（如 `let x: m.Qty` 的注解、service 绑定类型） | 生成 Rust 里出现非法类型名 / 检查误报 E503 | 归一化单测覆盖所有承载处；e2e 用 `as` 别名跑一遍 build + run |
| AST 与 HIR 名字不一致（AST 带前缀、HIR 不带）造成检查口径混乱 | 双重报错/漏报 | 明确边界：**AST 层看限定（模块检查），HIR/facts 层看裸名（其它检查 + codegen）**；写进代码注释与设计文档 |
| 限定前缀大小写规则与字段访问混淆（`sku.available_qty` 是字段） | 误报 E806 | 只有"前缀在限定集合内 **或** 后段大写开头且命中全局声明"才当限定引用；字段访问不命中全局声明表（小写）即忽略 |
| `ModuleUnit` 字段变更破坏既有测试构造 | 编译红 | Task 1 一并升级 `tests/module_check.rs` 的 `unit()` 辅助 |

---

## 6. 规格正确性检查（自查）

**由我拍定（工程判断，可推翻）**：

- `import models;` 同时允许未限定 `Sku` 与限定 `models.Sku`；`import models as m;` 只允许限定 `m.Sku`（不引入未限定名）。
- 新增 `E806_UNKNOWN_QUALIFIER`；别名/模块名撞名沿用 `E805`。
- 归一化放 HIR 与 facts 边界，AST 保持限定名。
- 选择性导入 `::{A, B}` 与重命名导入不在本刀。
- `demo/orders` 用 `as m` 升级做 dogfood。

**需要你拍板**：无（若不同意上面任何一条直接说，否则回「继续」我按此写实施计划并开工）。

---

## 7. 实施结果（2026-12-23）

A 阶段第三刀已落地，4 个任务完成（计划：`docs/superpowers/plans/2026-12-23-language-qualified-access.md`）。

**交付**：

- `import <模块> [as <别名>];` 语法（`ImportDecl.alias`）；限定类型文本（`m.Qty`、`Option<m.Qty>`、`Id<m.Sku>`、`type X = m.Qty;`）、限定路由名（`-> m.Rule`）解析。
- `normalize.rs`：`qualifiers_of` / `strip_type_qualifiers` / `strip_expr_qualifier(s)` / `normalize_hir` / `normalize_facts`；`hir::build_hir` 与 `facts::facts_of` 边界归一化（剥前缀），`analysis::type_interval` 也剥；契约文本同样剥。AST 保持限定名。
- `checks/modules.rs` 适配：`RefSite.qualifier`、别名映射、`import M;` 提供未限定名而 `import M as m;` 只提供限定名、限定引用不触发 E803/E804、`E806_UNKNOWN_QUALIFIER`、`E805` 扩为 import 绑定冲突、W120 认限定用法。
- `ALL_CODES` 36 → 37；spec 表同步；`demo/orders/src/service.heng` 改用 `import models as m;` / `import rules as r;` 做 dogfood。
- 用例：`module_parse` +4、`qualified_normalize`（5）、`module_check` +9、`module_build`（1）；文档（guide 3.8 / 诊断表 / 限制、README 中英、CHANGELOG）。

**与设计的偏差**（记录在执行台账）：

1. 归一化实现为「对构建好的 `HirProgram` / `ProgramFacts` 就地剥前缀」（`normalize_hir` / `normalize_facts`），而不是克隆 AST 预归一化。
2. `parse_type_kind` 的 `Id<…>` 实体与别名目标也改用限定标识符读取（`type SkuId = Id<m.Sku>;` / `type X = m.Qty;`）——Task 1 漏、Task 2 测试暴露。

**已知限制**：不支持选择性导入 `import m::{A, B};` 与重命名导入、嵌套 `mod`；`db.<Entity>` / `match` 模式里的限定名不支持（只有类型位置、表达式路径/调用、service 路由、契约文本剥限定）。
