# 设计：A 阶段第五刀 —— 泛型第一刀（`function` 的类型参数 + 内建约束）

日期：2026-12-23
状态：待批准
关联：`docs/design/overview.md` §3.3 D3（类型系统）、`docs/design/spec-v0.1.md`

---

## 1. 意图与为什么

到现在为止 Heng 的类型层是**封闭**的：只有内建泛型构造器（`Option<T>` / `Result<T, E>` / `List<T>` / `Map<K, V>` / `Id<T>`），用户写不出「同一个 `function` 对不同类型生效」的代码。于是：

- 有两条 rule 都需要「取较大值」「求和」「非空或默认值」这类通用逻辑，只能为每种类型复制一份 `function`（`MaxQty` / `MaxInt` / `MaxMoney`…）；
- `Option<T>`、`Result<T, E>` 能力也仅限于「声明」，无法写 `function UnwrapOr<T>(o: Option<T>, default: T): T` 这样真正泛型的工具；
- 一旦加上「泛型」，就要决定**约束怎么表达**与**怎么生成 Rust**——这一步走稳，后面的 trait / 闭包才有地基。

最小可用的一刀：**`function` 上的类型参数 + 两个内建约束**（`Numeric` / `Comparable`）。不做 trait、不做用户自定义约束、不做泛型 `rule` / `schema` / `type` 声明。这就是「能写通用的纯计算函数」。

---

## 2. 目标 / 非目标 / 反目标

### 目标

1. **语法**：`function` 名字后可带类型参数列表，每项可选一个内建约束：
   ```heng
   function Max<T: Numeric>(a: T, b: T): T { impl { if (a > b) { return a; } return b; } }
   function MaxOf<T>(o: Option<T>, default: T): T { impl { … } }        // 无约束（只能传递 / 比空）
   ```
   多个类型参数：`function Swap<A, B: Comparable>(a: A, b: B): Result<B, E>`。
2. **内建约束**（只此两个，`E9xx` 校验）：
   - `Numeric`：算术 + 比较（生成 Rust 的 `crate::runtime::Numeric` trait 约束：`PartialEq + PartialOrd + Copy + Add/Sub/Mul/Div/Rem`）。
   - `Comparable`：只比较（`PartialEq + PartialOrd + Copy`）。
   - 省略约束 → 无约束（Rust `T` 裸参数，只能在函数内传递、放进 `Option`/`Result` 等）。
3. **codegen**：直接生成 Rust 的**泛型函数**（不做自己的单态化）：
   ```rust
   pub fn max<T: crate::runtime::Numeric>(a: T, b: T) -> T { … }
   ```
   调用处不写类型实参（`Max(q1, q2)`，由 Rust 推断）；`handle_*` / `spec test` 照旧。
4. **检查**：
   - 约束名不是 `Numeric` / `Comparable` → 新码 `E901_UNKNOWN_CONSTRAINT`；
   - 同一条 `function` 里类型参数重名 → 新码 `E902_DUPLICATE_TYPE_PARAM`；
   - `function` 签名里引用了未声明的类型名（既不是内建、也不是已声明 type/schema/state/enum、也不是本函数类型参数）→ 复用 `E503_UNDECLARED_NAME`（`rule` 字段填 function 名）。
   - 类型参数出现在其它声明类型文本里（`T` 不在 `function` 签名/体内的允许位置）由 `E503` 覆盖（不含函数作用域的类型参数即未声明）。
5. **泛型与模块检查**：类型参数名（`T`）不是全局声明，模块检查对「不在声明表里的名字」直接忽略——天然不报（要有测试钉住，防止将来回归）。

### 非目标（本刀不做）

- **trait / 用户自定义约束**（`T: MyTrait`）与约束声明语法。
- 泛型 `rule` / `schema` / `type` / `enum` 声明；`List<T>` 的构造语法（列表字面量仍无）。
- **调用处显式类型实参**（`Max<Qty>(a, b)` / turbofish）——`<` 在表达式里的歧义留待以后；由 Rust 推断。
- 泛型的**契约变体**（`requires`/`ensures` 在类型参数上按约束语义做静态区间分析；本刀只做运行时断言 + `E404`/`W104` 现有逻辑对未知类型自然不判）。
- 闭包、`async`、可变区、单态化/特化、`where` 子句。

### 反目标（出现即算失败）

- 生成的 Rust 不是泛型而是某种「擦除/鸭子类型」的 hack。
- 类型参数被当作普通已声明类型名（例如偷偷注册成 `i64` 别名）导致签名写错也编译通过。
- 破坏既有 `E101`–`E806` 的语义或 `ALL_CODES` 长度校验。

---

## 3. 方案比较（选型记录）

### 方案 1（选中）：生成 Rust 泛型函数 + 两个内建约束 trait（runtime 里定义）

- **好处**：编译器不需要自己的类型推断/单态化——Rust 的泛型与推断接管；约束用 Rust trait 表达，并在生成的 `runtime.rs` 里用一页代码定义两个 trait（`Numeric` / `Comparable` + blanket impl），零外部依赖；Heng 侧只需解析、检查、把类型参数名告诉 `rust_type_name`。
- **代价**：错误信息里会出现 Rust 的 trait 名（`the trait bound T: Numeric is not satisfied`），Heng 侧不做「约束是否够用」的静态分析——用错运算符会在 rustc 阶段报错。

### 方案 2：在 hengc 里自己做单态化（为每个调用点实例化一份 `Max_Qty`）

- **好处**：错误信息更贴近 Heng；理论上有过头。
- **代价**：需要 Heng 自己的类型推断 + 调用图 + 代码膨胀管理；这一刀的工作量数倍，且把「Rust 后端只是消费者」的原则倒过来了。**不选。**

### 方案 3：只做「隐式泛型」（`Option<T>` / `Result<T,E>` 内置，不给用户写）

- **好处**：零改动（今天已经如此）。
- **代价**：不解决用户想复用纯计算的问题。**不选。**

**选型结论**：方案 1。

---

## 4. 设计

### 4.1 语法

```heng
function Max<T: Numeric>(a: T, b: T): T {
  impl { if (a > b) { return a; } return b; }
}

function UnwrapOr<T>(o: Option<T>, default: T): T {   // 无约束
  impl { return match (o) { Some(v) => v, None => default }; }
}

function PairMax<A: Comparable, B: Numeric>(a: A, b: B): Result<B, E> { … }
```

解析规则：
- 类型参数表出现在 `function` 名字之后、`(` 之前：`<` 若干 `名字 [: 约束名]` 用逗号分隔 `>`。
- 只对 `function` 允许（`rule` 名字后出现 `<` 不识别为泛型——现有行为是参数表解析失败后恢复）。
- 类型参数名建议大写单字母（`T` / `A`），不强制。

### 4.2 约束语义与 Rust 映射

| Heng 约束 | 生成的 Rust 约束 | 允许的操作 |
|---|---|---|
| `Numeric` | `crate::runtime::Numeric` | `+ - * / %`、`> >= < <= == !=`、传值（`Copy`） |
| `Comparable` | `crate::runtime::Comparable` | `> >= < <= == !=`、传值 |
| （无） | 无 | 只能传递 / 放进 `Option<T>`/`Result<T, E>` 等 |

生成的 `runtime.rs` 里新增（std-only）：

```rust
pub trait Numeric:
    PartialEq + PartialOrd + Copy
    + std::ops::Add<Output = Self> + std::ops::Sub<Output = Self>
    + std::ops::Mul<Output = Self> + std::ops::Div<Output = Self> + std::ops::Rem<Output = Self>
{}
impl<T> Numeric for T where T: PartialEq + PartialOrd + Copy + std::ops::Add<Output = T> + … {}

pub trait Comparable: PartialEq + PartialOrd + Copy {}
impl<T: PartialEq + PartialOrd + Copy> Comparable for T {}
```

（`runtime.rs` 是自包含模块：放在 hengc 里时是 `crate::runtime::Numeric`，生成项目里也同名。）

### 4.3 HIR / codegen 的表示（关键实现点）

- `HirFunction` 新增 `type_params: Vec<HirTypeParam { name: String, constraint: Option<String> }>`；
  `parse_function_decl` 产出 `FunctionDecl.type_params`（`ast.rs` 加 `TypeParamDecl { name, constraint }`）。
- **让 `rust_type_name(hir, "T")` 返回 `"T"`**：`HirTypeKind` 增加 `TypeParam { name: String }` 变体；`build_hir` 把每个 `function` 的类型参数登记进 `program.types`（`HirType { name: "T", kind: TypeParam }`）。这样：
  - `rust_type_name` 走既有「已声明类型 → 原名」分支，`Option<T>` / `Result<T, E>` 的泛型实参递归映射自动成立；
  - `generate_types` 对 `TypeParam` 生成**空**（不产出任何 Rust 项）；
  - `json_kind_of_rust` / `analysis::type_interval_hir` / `service::bindable_type` 等对 `TypeParam` 的兜底（不 panic）。
  - 约束：**登记进 `hir.types` 的类型参数不能被 `facts` 看见**（facts 由 AST 抽，不含 type param），所以 E501/E503/E502 等既有检查不会把 `T` 当已声明类型放行 rule 里的 `T`——`T` 只在 function 签名/体内有效。
- `generate_function`：签名参数列表里加入 `type_params`：
  `pub fn max<T: crate::runtime::Numeric>(a: T, b: T) -> T { … }`（无约束项只写 `T`）。
- 泛型函数里的 `requires` / `ensures` 断言：照旧生成（比较运算由 `Numeric`/`Comparable` 提供）。

### 4.4 检查（新码 `E9xx`）

| 码 | 级别 | 触发条件 | 纠正方向 |
|---|---|---|---|
| `E901_UNKNOWN_CONSTRAINT` | ERROR | 类型参数的约束名不是 `Numeric` / `Comparable` | 改用内建约束名，或去掉约束 |
| `E902_DUPLICATE_TYPE_PARAM` | ERROR | 同一条 `function` 的类型参数重名 | 改成不同名字 |

- 未知类型名（function 签名里）：复用既有 `E503_UNDECLARED_NAME`——在 `checks/function.rs::check_function_program` 里对每个 function 的参数/返回类型做「已知类型 ∪ 内建 ∪ 自己类型参数」校验（用 breakup 出的类型基础名，含泛型实参）。
- `ALL_CODES` 37 → **39**；`docs/design/spec-v0.1.md` 诊断表加 2 行（`spec_sync` 锁定）。

### 4.5 验收（测试）

1. **解析**（`tests/generic_parse.rs`）：`Max<T: Numeric>`、多参数、无约束参数解析进 `FunctionDecl.type_params`；`rule` 名字后写 `<` 不误当泛型。
2. **检查**（`tests/generic_check.rs`）：`E901`（未知约束）、`E902`（重名）；签名里未知类型名 → `E503`（`rule` 字段是 function 名）；泛型 function 的签名（`T` / `Option<T>` / `Result<T, E>`）零诊断；模块检查对类型参数名不报（跨文件 `pub function Max<T: Numeric>` + `import` 后调用）。
3. **codegen 单测**（`codegen.rs` 内）：`generate_functions` 产出 `pub fn max<T: crate::runtime::Numeric>(a: T, b: T) -> T`；无约束为 `<T>`；`Option<T>` 参数映射正确；`generate_types` 对 `TypeParam` 不产出东西。
4. **端到端**（`tests/generic_e2e.rs`）：项目里
   - `pub function Max<T: Numeric>(a: T, b: T): T` 与 `pub function UnwrapOr<T>(o: Option<T>, default: T): T`，
   - 一条 rule 调 `Max(1, 2)`（字面量）与 `Max(qty, 3)`（`Qty` 参数），`UnwrapOr` 传 `Some`/`None`；
   - `hengc build` 成功，跑生成程序断言输出正确值（如 `rule R => Ok(3)`）。
5. **回归**：`cargo fmt/clippy/test --workspace` 全绿；`bash demo/run.sh` 跑通。

### 4.6 文档

- `docs/guide.md`：3.7 `function` 小节加泛型与约束（表：`Numeric` / `Comparable` / 无约束）；限制节：「泛型只支持 `function` 的类型参数 + 内建约束；没有 trait / 用户约束 / 调用处类型实参 / 泛型类型与 rule」。
- `README.md` / `README.en.md`：能力行补泛型 function；路线图加一行 M6（第五刀）。
- `CHANGELOG.md` `[Unreleased]` Added 补一段（含 `E901` / `E902`）。

---

## 5. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 把 `T` 注册进 `hir.types` 后污染既有检查（E501/E503 把 rule 里的 `T` 当合法类型） | 非法类型名被放行 | 只登记进 `HirProgram.types`（codegen 用），**不**进 `facts`（E5xx 用 facts）；写一条"rule 里用 `T` 仍报 E503"的测试 |
| `HirTypeKind` 新变体破坏既有 match | 编译失败 / 运行 panic | 编译器穷尽性会报出所有 match 点；`TypeParam` 一律走「不生成 / 兜底」，并补单测 |
| 无约束泛型用了算术 → 在 rustc 阶段才报错 | 错误信息是 Rust 的 | 文档写明「约束决定可用运算符」；`Numeric`/`Comparable` 覆盖常见场景 |
| `generate_types` 输出空导致 `pub type` 缺失 | 生成项目编译失败 | 单测钉住 generate_types 对 TypeParam 零输出但其它类型照旧 |
| `service` / `spec test` 里出现泛型 function | 不能实例化 / 绑定失败 | 泛型 function 不入规则路由（service 仍只路由 rule）；`spec test` 只针对 rule；文档写明 |

---

## 6. 规格正确性检查（自查）

**由我拍定（工程判断，可推翻）**：

- 语法 `function Name<T: Constraint, ...>(...)`；约束只有内建 `Numeric` / `Comparable`。
- 生成 Rust 泛型函数（不做自制单态化）；约束映射到 `runtime.rs` 里的两个 trait。
- 类型参数登记为 `HirTypeKind::TypeParam`（只在 `hir.types`，不进 facts）。
- 新码 `E901_UNKNOWN_CONSTRAINT` / `E902_DUPLICATE_TYPE_PARAM`；未声明类型名复用 `E503`。
- 调用处不写类型实参（Rust 推断）；泛型 `rule` / `type` / `schema` / trait 全部不做。

**需要你拍板**：无（不同意哪条直接说；否则回「继续」我写实施计划并开工）。
