# Heng 语言总体设计（v0.1 设计总纲）

> 状态：v0.1 设计总纲，作为实现的基线；M0–M2 已落地到 `hengc` 原型，当前实现状态见 [README](../../README.md)。
> 本文档是「做什么」的决策集合；语法细节、诊断码、示例代码以 [`spec-v0.1.md`](spec-v0.1.md) 为准（本文档与其冲突时，以本文档的**决策**为准，以规范草案的**具体语法**为准）。
> 命名统一使用 **Heng（衡）**。历史代号 Aegis 已废弃。

---

## 1. 意图与动机

### 1.1 一句话

**Heng 是一门通用编程语言，人与 AI 共同编写 `.heng` 源码；它的签名特性是内建的「契约层」——把业务不变量、状态跃迁合法性、副作用范围写成编译器强制的规格，而不是注释。**

### 1.2 为什么

AI 写代码的瓶颈已经从「能不能写出来」变成「写出来的东西你敢不敢上」。当前解法要么靠人肉 Review（慢），要么靠事后测试补漏（贵）。Heng 的赌注是：

> **把人类对业务规则的判断力，在写代码之前就沉淀成机器必须遵守的边界；AI 的自由度被压缩在「实现怎么写」，而「什么绝对不能发生」由类型系统与契约强制。**

### 1.3 相对 Rust 的差异化定位

Rust 已经在「让 AI 生成的代码可被信任」上走了很远，但它的护栏是**内存安全**（所有权/借用），代价是：

- AI 生成的代码大量栽在生命周期与借用错误上，且这些错误与业务语义无关，修复需要人重新理解 Rust 的心智模型；
- 业务不变量（余额不能为负、跨租户不可见、必须幂等）在 Rust 里只能靠运行时断言、模糊测试或架构约定，**没有语言级一等位置**。

Heng 的取舍：**放弃借用检查作为主要护栏，改用「契约」作为主要护栏**。

| 维度 | Rust | Heng |
|---|---|---|
| 主要安全来源 | 所有权 + 借用检查 | 精炼类型 + 契约（requires/checks/ensures）+ effects 白名单 + 状态机 |
| AI 常见失败模式 | 生命周期/借用错误（与业务无关） | 契约未覆盖的逻辑漏洞（直接指向业务语义） |
| 内存模型 | 无 GC，资源释放可预测 | **由后端决定**（v0.1 = Rust 后端 = 无 GC） |
| 业务规则表达 | 靠约定/框架/DSL | 一等构造 `rule` |

### 1.4 成功标准（v0.1 结束时必须成立）

1. `hengc check` 对一个中等规模项目的**全量静态检查 < 300ms**（AI 试错循环不能被工具链拖垮）。
2. 一个真实的库存/账务场景（`ReserveStock`、`PayOrder`）从 `.heng` 源码**编译出原生可执行文件**并跑通，包含事务、Outbox、乐观锁。
3. AI 生成的 `impl` 块，**越界副作用与非法状态跃迁在编译期被拦截**（不是运行时才发现）。
4. 契约写完后，一条命令生成边界用例与属性测试，且这些测试**能抓到 AI 实现里的真实 bug**（至少 1 个真实案例）。

---

## 2. 目标 / 非目标 / 反目标

### 2.1 目标

- **G1** 通用编程能力：模块、函数、类型、集合、错误处理、并发、I/O 足以写出完整业务系统（服务、CLI、批处理）。
- **G2** 契约层是一等构造，且**可被静态检查**：`effects` 越界、非法跃迁、事务内直接 `return`、幂等键缺失等在编译期报错。
- **G3** 编译到原生可执行文件（不用 VM、不用解释器）。
- **G4** 工具链对 AI 友好：诊断可 JSON 化、错误信息可操作、错误密度低；校验器有快路径。
- **G5** 实现可替换：契约与测试集不变时，AI 可整体重写 `impl` 而不影响调用方。
- **G6** 后端可插拔：v0.1 只交付 Rust 后端，但契约/effects 的语义**只在 IR 层定义一次**，为后续 Go/JVM 后端留口。

### 2.2 非目标（v0.1 不做）

- 用户自定义泛型函数、trait/接口抽象、宏、元编程、动态类型、隐式转换、null。
- 图形/GPU/内核/系统编程方向。
- 分布式一致性协议实现、ORM、HTTP 框架（只做必要的基础设施适配）。
- 多后端（v0.1 只 Rust）。
- 包管理器与第三方生态（Heng 内部库用普通 Rust crate 组织）。

### 2.3 反目标（出现了就算失败）

- **为了通用而通用**：v0.1 出现大量「语言理论完整性」驱动的复杂度（泛型系统、类型推断的完备性），而这些不服务于 G2。
- **把 Rust 的心智负担转嫁给用户**：任何要求用户理解所有权/生命周期才能写对的 Heng 代码，都视为设计失败。
- **契约沦为注释**：如果 `contract` 块可以随便写而不被检查、也不影响运行时行为，G2/G4 直接失败。
- **诊断洪水**：一次检查吐出上百条与业务无关的错误，等于没有护栏。

---

## 3. 关键设计决策

> 标注含义：**[已定]** = 已有文档明确；**[提议]** = 本次由我拍板、你可否决；**[待你拍板]** = 见 §9。

### 3.1 D1 内存与所有权模型 —— [提议]

**Heng 没有所有权与借用检查。核心规则三条：**

1. **默认不可变**：所有值类型不可变；赋值即拷贝（对大对象是廉价的结构共享，见下）。
2. **无引用类型**：v0.1 不提供 `&`、不提供返回引用的函数、不提供捕获可变状态的闭包。闭包只能捕获不可变值。
3. **状态在数据库，不在内存**：业务状态由 DB 持有；Heng 程序通过 `effects` 声明的读写访问它。内存里的「可变」只存在于 `transaction` 块内部，由编译器生成局部独占的可变变量，用户看不见。

**集合与持久化结构**：`List<T>`/`Map<K,V>` 在 Heng 侧是**不可变持久化结构**（写时复制），底层用 Rust 的 `im`/结构共享实现；大集合的批量变更在事务内一次提交。

**为什么这么定**：
- 直接兑现「把 AI 的失败模式从借用错误换成业务语义错误」这个核心承诺。
- 让「Heng → Rust」的映射几乎**自动 borrow-clean**：值随所有权移动，无共享可变，Rust 侧不需要 `Rc<RefCell<>>` 体操。
- 与「业务状态在 DB、契约管边界」的定位天然吻合。

**代价（明确承认）**：
- 内存内高频原地更新（图算法、大数组重排）表达笨拙 → v0.1 靠不可变持久化结构缓解，v0.2 再评估内联可变区。
- 零拷贝/FFI 调用要等后端成熟。

**风险**：若将来业务出现「共享缓存 + 复杂本地算法」为主的核心场景，这个模型会显吃力。对策：v0.2 引入受控的 `mutable` 区域（内部可变性，编译期保证不外泄）。

### 3.2 D2 后端策略 —— [已定，A + C 的底]

- **v0.1 唯一后端：Rust**（`cargo` 产出原生二进制，无 GC，资源释放可预测，对齐「低延迟、高并发、强确定性的账务与库存引擎」）。
- **后端边界定义在 IR**：契约断言、effects 表、状态机、事务边界都在 **HIR**（Heng IR）层有唯一定义；Rust 后端只是 IR 的一个消费者。
- 后续后端顺序（不在 v0.1 承诺）：Go（GC、编译快、企业服务生态）→ JVM/TS（生态接入）。
- **GC 属后端**：Heng 语言规范里不出现 GC、内存池、分配器等概念；业务侧只声明「资源与延迟预算」（如单次执行耗时上限、最大写行数、事务隔离级别）。

**契约层的后端无关表达**：Heng 源码里不出现 `sqlx`、`async`、具体 SQL；这些由后端绑定层提供。**effects 的表/事件名是 Heng 语义，SQL 是 Rust 后端的实现细节。**

### 3.3 D3 类型系统 —— [提议]

**基础类型**：`Int(i64)`、`UInt(u64)`、`Bool`、`String`、`Bytes`、`Decimal`（定点，带币种与精度）、`Timestamp`（UTC 瞬时）、`Duration`。

**精炼类型（refinement）**——这是「数值边界」的落点：

```
type Quantity = Int(min: 1);
type StockQty = Int(min: 0, max: 1_000_000);
type Amount   = Decimal(cur: CNY, scale: 2, min: 0);
```

**检查分两层（诚实区分）**：

| 情形 | 检查时机 | 手段 |
|---|---|---|
| 字面量/常量表达式违反 refinement | **编译期** | 类型检查器直接拒绝 |
| 运行期才知道的值违反 refinement | 运行时 | 在构造点插入断言（后端生成 `assert!`）+ 生成属性测试 |
| 跨对象不变量（`ensures` 里的 `*_after` 比较） | 运行时 | 事务后断言 + 生成测试 |

> 规范草案里「静态分析能在运行前拦截大量逻辑矛盾」这句话，按上表**必须分层表述**：能静态证伪的只有单值 refinement 与 effects/状态机/事务结构；跨对象不变量一律运行时断言。**[提议]** 我会据此修订规范第 3 节措辞。

**领域 ID**：`type SkuId = Id<Sku>;` —— 零成本 nominal newtype，禁止 `SkuId` 与 `OrderId` 互传。

**枚举/联合**：`enum` 变体、`Option<T>`、`Result<T, E>`。

**泛型**：v0.1 只提供**内置泛型构造器**（`Id<T>`、`Option<T>`、`Result<T,E>`、`List<T>`、`Map<K,V>`、`Ref<T>`），**不支持用户自定义泛型函数或 trait**。[待你拍板 Q3]

**转换**：无隐式转换。显式 `as` 仅允许无损且已声明的 widening；`Int` → `Quantity` 需显式 `Quantity(x)` 构造并触发 refinement 断言。

**空值**：无 `null`。缺失一律 `Option<T>`，必须显式处理（`match`/`?`）。

### 3.4 D4 契约层语义（语言的心脏）—— [提议/细化]

```
rule ReserveStock(sku_id: SkuId, order_id: OrderId, qty: Quantity)
     : Result<ReservationStatus, ReserveError>
{
  intent      { ... }   // 人：这段业务要干什么（自然语言 + 关键约束）
  idempotency { ... }   // 幂等键、匹配字段、冲突策略
  context     { ... }   // 只读快照（编译期确定读集合）
  contract    { requires / checks / ensures }
  effects     { read / write / emit }
  impl @ai    { ... }   // 实现体
}
```

**语义细则**：

1. **`context` 只读**：`context` 块中的读取产生 `*_before` 快照，且**只允许** `effects` 中声明为 `read` 的表。context 里出现写操作 → **E402**。
2. **`*_after` 的来源（规范草案的缺口，必须补）**：`ensures` 里用到的 `*_after` **由编译器从 `effects` 声明的写操作合成**——写操作的最终参数即该字段的 after 值（如 `db.Sku.set_available(available_qty: next_qty)` ⇒ `sku_after.available_qty == next_qty`）。若 `ensures` 引用了没有写操作对应的 after 值 → **E401**（契约不可验证）。
3. **契约欠覆盖**：impl 里有写操作，但 `ensures` 未覆盖对应 after 状态 → **E405**（`AFTER_SNAPSHOT_MISSING`）。这正是「防止 AI 悄悄改了数据却没写不变量」的关键闸门。
4. **`requires`**：调用点参数是常量时可静态检查；否则运行时断言于被调函数入口。
5. **`checks`**：运行时断言（依赖 DB 状态，不可能静态）。
6. **`ensures`**：成功分支在正常返回路径断言（after 由写参数合成）；失败分支在失败返回路径断言（after 取出口处重读的实际状态）；失败即回滚并返回错误。
7. **状态跃迁**：只能经 `transition(cur, next, expected_version: v)`；目标不在 `state.transitions` → **E101**（编译期）；缺 `expected_version`/`when` → **W102**。
8. **事务**：`transaction { ... }` 内禁止 `return`，业务失败走 `raise` 并尝试回滚；缺 `on_abort` 或块内 `return` → **E301**（编译期）。后端 `begin` / `commit` / `rollback` 错误必须显式处理：begin 失败不执行事务体，rollback 失败同时报告业务与后端错误，commit 失败只报告明确故障，不承诺已提交或已回滚。
9. **effects 白名单**：impl 内任何写/事件调用必须在 `effects` 声明 → **E201**；出现 `all`/`many`/范围写 → **E202**。**这是最强的一条编译期护栏。**
10. **幂等**：`idempotency` 块必须在 `context` 之前声明（**E403**），key 字段必须出现在函数签名中。

**v0.1 诊断码总表**（在规范草案 4 条基础上补全）：

| 码 | 级别 | 含义 |
|---|---|---|
| `E101_INVALID_TRANSITION` | ERROR | 跃迁目标不在合法集合 |
| `W102_MISSING_CONCURRENCY_GUARD` | WARN | `transition` 缺 `expected_version`/`when` |
| `W103_MISSING_ENSURES` | WARN | rule 有写操作但 `ensures` 为空 |
| `E201_UNDECLARED_EFFECT` | ERROR | 使用了未在 `effects` 声明的写/事件 |
| `E202_EFFECT_SCOPE_EXCEEDED` | ERROR | 写范围超出单行/受控范围 |
| `E301_UNSAFE_TRANSACTION_EXIT` | ERROR | 事务内 `return` 或缺 `on_abort` |
| `E401_CONTRACT_UNVERIFIABLE` | ERROR | `ensures` 引用了无法获得的值 |
| `E402_CONTEXT_SIDE_EFFECT` | ERROR | `context` 中出现副作用 |
| `E403_IDEMPOTENCY_ORDER` | ERROR | `idempotency` 声明位置/键不合法 |
| `E405_AFTER_SNAPSHOT_MISSING` | ERROR | 写操作未被 `ensures` 覆盖 |
| `E501_TYPE_MISMATCH` | ERROR | 类型不匹配 |
| `E502_REFINEMENT_VIOLATION` | ERROR | 常量违反精炼约束 |
| `E503_UNDECLARED_NAME` | ERROR | 未声明的类型/变量/函数 |

### 3.5 D5 并发、事务与一致性 —— [提议]

- **并发守卫**：`expected_version`（乐观锁）为主；`when`（条件谓词）为辅。缺守卫 → W102。
- **事务**：单 rule 的 `transaction` 块 = 一个原子边界；后端映射为 DB 事务（PG 走 `BEGIN/COMMIT`）。
- **Outbox**：`emit(..., delivery: outbox)` 写入同事务的 outbox 表，由独立投递器消费。**Heng 只保证「同事务写入」，不实现投递器**（投递器属于宿主应用）。
- **隔离级别**：rule 可声明 `isolation: read_committed | repeatable_read | serializable`，作为资源预算的一部分；默认 `read_committed`。
- **性能红线不是 CPU 周期**：真实瓶颈是 DB 往返次数、锁粒度、事务体积、冲突率。因此 `effects` 声明 `max_rows`、`versioned`，静态检查器**在编译期**就能提示「一次 rule 写了 N 张表 / 事务跨 M 行」这类业务级问题。

### 3.6 D6 编译管线 —— [提议]

```
.heng 源
   │  lex / parse
   ▼
 AST ──► HIR（类型化 IR：类型表、state 图、rule 契约、effects 表、事务边界）
   │      ├─► 类型检查（refinement、ID、枚举）
   │      ├─► 契约检查（E4xx：contract 可验证性、欠覆盖、idempotency）
   │      ├─► effects 检查（E201/E202）
   │      ├─► 状态机检查（E101/W102）
   │      └─► 事务检查（E301）
   │           ↓ 契约降级（contract lowering：插入运行时断言）
   ▼
 HIR ──► Rust 后端 codegen ──► Rust 源码（cargo 项目）──► 原生可执行文件
   └─► Spec-to-Test 生成 ──► Rust 集成测试（cargo test）
```

**两条关键设计**：

1. **校验器快路径**：`hengc check` **只跑前端**（不 codegen、不调 cargo、不连 DB），毫秒级返回；`hengc build` 才走后端。这是 AI 试错闭环的命脉。
2. **纵深防御**：Rust 后端把 `effects` 编译成**能力受限的上下文对象**——函数签名上只暴露本 rule 声明过的表操作。于是即使前端检查漏了，生成的 Rust 依然**在 Rust 编译期**越不了界。这是 Heng 护栏的第二道保险。

**后端映射表（v0.1）**：

| Heng | Rust 后端 |
|---|---|
| `type SkuId = Id<Sku>` | `struct SkuId(u64, PhantomData<Sku>)` + From/Into |
| `state` + `transitions` | `enum` + 生成的 `transition` 守卫（运行时断言 + 编译期 E101） |
| `rule` | `fn` + `mod contract_checks` |
| `contract` | 生成的 `assert!` / `debug_assert`（release 下保留关键断言） |
| `transaction { }` | `sqlx::Transaction`；`raise` → `Err` + 回滚 |
| `effects` | `EffectsCtx` 能力对象（只暴露声明过的操作） |
| `emit(delivery: outbox)` | 同事务内 `INSERT INTO outbox` |
| `idempotency` | 幂等表唯一索引 + 冲突处理 |

### 3.7 D7 AI 协同闭环 —— [已定方向，细化]

这是 Heng 与普通语言的核心差异，必须做成工具链的一等能力：

- **`hengc check --format=json`**：结构化诊断（`code`、`severity`、`rule`、`span`、`message`、`suggestion`、`related`）。AI 消费的是 JSON，不是给人看的文本。
- **契约覆盖率报告**：`hengc coverage --rule ReserveStock` → 哪些 effects 有 ensures 覆盖、哪些状态跃迁未测试、哪些错误分支未覆盖。
- **Spec-to-Test**：`hengc spec test --rule X` 自动生成：边界用例（refinement 的 min/max、状态跃迁的全边、枚举全组合）、属性测试（不变量随机输入）、错误分支用例。**生成物落到 Rust 测试文件，AI 可以继续读和改。**
- **失败即上下文**：契约断言失败时输出「违反的不变量 + before/after 快照 + 相关 rule」，直接喂回 AI。
- **模板化生成**：`hengc new rule --template reserve_stock` 生成带完整契约骨架的 rule 模板（契约先行的实际载体）。

### 3.8 D8 双视图 —— [已定方向]

- **架构/契约视图（给人）**：折叠实现，展开模块边界、数据流向、状态机图、契约条件、风险标记、变更影响范围。输出 Markdown/Mermaid + 编辑器面板。
- **实现/证据视图（给 AI 与排障）**：完整实现、生成测试、覆盖率、约束检查结果。
- v0.1 交付形式：**`hengc view --rule X --mode arch|impl` 生成文档** + LSP 的折叠/跳转支持。

### 3.9 D9 函数、错误与模块 —— [提议]

**rule vs function**：
- `function` 是纯计算单元：输入到输出的确定性映射，**不得**有 I/O、不得写状态、不得读 DB；可被任意 rule 的 `impl` 调用。函数也可有自己的 `requires`/`ensures`（纯断言，不涉及快照）。
- `rule` 是带业务状态变更的单元，拥有 `intent`/`idempotency`/`context`/`contract`/`effects`/`impl` 全部结构。
- **rule 可以调用 function，function 不能调用 rule**（避免把副作用藏进"纯"函数里）。
- `impl` 内部可以再声明局部 `function`（便于 AI 把长实现拆成可单测的小块），但局部 function 同样受"纯计算"约束。

**错误处理**：
- 显式 `Result<T, E>`，无异常。`raise E` 触发事务回滚；`?` 运算符传播错误；`return Err(...)` 只允许出现在 `transaction` 块**之外**（块内 `return` 触发 E301）。
- 错误类型是普通枚举，用户可自定义 `enum ReserveError { SkuNotFound, InsufficientStock, ... }`。
- 契约断言失败 = 运行时错误（不可恢复），与业务错误区分：业务错误进 `Result`，契约违反直接 panic/回滚并保留 before/after 快照上下文。

**模块与文件组织**：
- 一个 `.heng` 文件可包含多个 `type`/`state`/`function`/`rule` 声明；跨文件引用用 `import path::to::name;`（v0.1 扁平路径 + `mod` 嵌套，无包管理）。
- 可见性默认模块私有，`pub` 显式导出。
- 命名冲突需显式 `as` 别名。

---

## 4. 仓库与工程形态

```
heng/
├── hengc/            # 前端：lexer/parser/类型检查/契约检查/effects 检查（Rust）
├── heng-backend-rust/# Rust 后端：HIR → Rust 代码 + 运行时
├── heng-runtime/     # 运行时支撑：事务、outbox、effects ctx、断言与错误类型
├── heng-testgen/     # Spec-to-Test 生成器
├── heng-lsp/         # 语言服务（后续）
├── docs/             # 规范与设计文档
└── examples/         # 真实业务样例：inventory / accounting
```

- **单 cargo workspace**，Rust 1.98（环境已就绪）。
- **迁移动作**：现有 `../prototype/rust-checker-prototype.md` 中的原型代码**落成 `hengc` 的真实 crate**，保留其 8 个诊断码与单测作为第一批回归测试。这是 M0 的第一件事。

---

## 5. 里程碑

| 里程碑 | 内容 | 验收 |
|---|---|---|
| **M0** 地基 | cargo workspace；原型代码迁入 `hengc`；lexer/parser/检查器骨架；现有 8 个诊断码跑通真实单测 | `cargo test` 全绿；`hengc check` 能对规范草案里的 `ReserveStock` 示例报出正确诊断 |
| **M1** 静态护栏 | 类型系统 + 精炼类型 + 领域 ID + 状态机 + effects 白名单 + 契约可验证性 + 完整诊断码表 | 人为植入 7 类典型错误（越界写、非法跃迁、事务内 return、契约不可验证、欠覆盖…），全部被编译期拦截 |
| **M2** 可执行 | HIR 定稿；Rust 后端 codegen；事务/乐观锁/Outbox 映射；编译出原生二进制 | `ReserveStock` 样例：编译 → 运行 → 事务回滚验证 → 幂等重放验证 |
| **M3** AI 闭环 | `check --format=json`；契约覆盖率；Spec-to-Test 生成 + 属性测试；失败上下文输出 | 契约变更 → 自动生成新边界用例 → 抓到 AI 实现里的 ≥1 个真实 bug |
| **M4** 体验 | 增量校验（目标 <300ms）；双视图输出；LSP 骨架；模板生成 | 1000 行量级项目全量 check < 300ms |

---

## 6. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| Heng → Rust 的 borrow-clean 映射在复杂用例失败 | 阻塞后端 | D1 的限制（不可变、无引用、无捕获可变）就是为此刻意收窄的子集；先做子集，不扩语言 |
| 契约被写成「装饰」 | 核心理念失败 | E405 欠覆盖闸门 + 覆盖率报告 + 生成测试强制消费契约 |
| 诊断洪水 | AI 无法消费 | 契约检查按 rule 聚合；同类错误合并为一条并列出全部位置 |
| 校验器慢 | AI 试错闭环崩 | 快路径只跑前端 + 增量缓存（按 AST 哈希） |
| 规范与实现漂移 | 文档不可信 | 规范里的每个语法片段都必须有对应的真实单测用例（放进 `examples/` + `tests/`） |
| 后端不可插拔 | 被 Rust 绑死 | effects/契约语义只在 HIR 定义；后端不得反向影响语言语义 |

---

## 7. 明确不写进本设计的内容

- 完整语法文法（EBNF）→ 归 `spec-v0.1.md` 后续修订。
- 具体诊断消息文案与测试用例全文 → 归 M1/M3 的实现计划。
- 前端算法（类型推导、refinement 求解）细节 → 归实现计划，本文档只定语义与检查时机。
- Rust 后端代码生成的具体模板 → 归 M2 实现计划。

---

## 8. 备选方案（为何没选）

| 方案 | 权衡 | 结论 |
|---|---|---|
| **A. 转译到 Rust（选中）** | 无 GC、强确定性、生态有 sqlx/tokio；代价是编译两跳 | ✅ v0.1 采用 |
| B. 转译到 Go | GC、编译快、企业服务生态；契约检查受 GC 停顿影响尾延迟，且"确定性账务引擎"目标打折 | 留作 v0.2 第二后端 |
| C. 自有 IR + 多后端从零开始 | 最干净，但前期无产物、风险最高 | 采纳其**思路**（IR 为唯一语义层），不采纳其**节奏** |
| D. 只做前端校验器，不产出可执行程序 | 最快拿到 AI 闭环 | 已被「必须编译出可执行程序」否决；但其内容拆入 M3 提前交付 |
| E. Rust 式所有权 + 借用检查 | 护栏强，但 AI 失败模式与业务无关，与核心承诺冲突 | 否决（见 D1） |

---

## 9. 需要你拍板的四个问题（本轮一次性提出）

**Q1 · Schema 从哪来？**
effects 要绑定具体表结构，需要字段级信息（`sku.available_qty`、`res.version`）。三种来源：
 (a) Heng 侧新增 `schema` 块声明表与字段（语言自带 DDL 能力，自洽但要多写一套）；
 (b) 读取现有 SQL migration/DDL，由工具生成类型（Heng 不管 DDL，但多一个解析器与漂移风险）；
 (c) 后端从数据库反射/编译期拉取（需要 live DB 或 sqlx offline 机制）。
*我的建议*：(a) + 与 (c) 校验——Heng 声明为唯一真源，后端编译期对照实际 DB 校验漂移。
*若不选，后端类型生成与契约字段引用的机制会完全不同。*

**Q2 · v0.1 支持哪些数据库？**
后端可执行路径必须落到具体 DB。选项：仅 PostgreSQL；PG + SQLite（测试用）；PG + MySQL。
*我的建议*：PG（生产目标）+ SQLite（本地/CI 快速跑测试），MySQL 押后。

**Q3 · v0.1 要不要抽象（trait/接口）与用户泛型？**
真实业务系统几乎必然需要「同一套规则跑在多租户/多仓储上」。但 trait + 用户泛型会把编译器复杂度拉高一个量级。
*我的建议*：v0.1 **不做** trait 与用户泛型；用**代码生成 + 模板**（`hengc new rule --template`）覆盖复用需求；把 trait 放 v0.2，并接受「v0.1 复用靠生成」这个明确限制。

**Q4 · 并发与 I/O 模型（我在自查中发现的设计缺口，必须补）**
G1 要求「能写出完整业务系统」，但并发与 I/O 的表达方式从未定义，它会直接决定类型系统里有没有 `Future`、语法里有没有 `await`，以及后端是 tokio 还是阻塞式。
选项：
 (a) `async`/`await` + `Future` 进类型系统（贴近 Rust/Go，代价：编译期借用检查被迫回来，与 D1 冲突）；
 (b) 阻塞式同步语法，I/O 一律经 `effects` 声明（贴近 Go 的 goroutine+阻塞心智，但 Heng 无 goroutine 则并发只能靠宿主多线程/多进程）；
 (c) 同步语法 + 显式 `spawn`/channel 构造（自造一套，风险高）；
 (d) v0.1 不提供用户级并发原语，Heng 程序只写「业务规则程序」，并发由宿主（Rust 后端的 tokio runtime 或宿主进程）承担。
*我的建议*：**(b)**——Heng 侧语法保持同步，I/O 只允许出现在声明了 effects 的位置（这样 I/O 与业务逻辑天然分离，AI 也不容易写出隐藏副作用）；并发由后端运行时提供，v0.1 不给用户 spawn/await，v0.2 再引入 `async` 变体。
*若选 (a)，D1 的「无借用检查」需要重做，编译复杂度显著上升。*

---

## 10. 本文档中由我拍板的关键选择（供你复核）

| 编号 | 选择 | 理由 |
|---|---|---|
| D1 | 无所有权/借用检查；值不可变；状态在 DB；内存内可变仅在事务块内 | 兑现「AI 失败模式 = 业务语义错误」；让 Rust 映射自动 borrow-clean |
| D2 | 契约/effects 语义只在 HIR 定义一次；Rust 后端只是消费者 | 保证后端可插拔 |
| D3 | 基础类型 + 精炼类型 + 领域 ID；泛型仅内置构造器；无隐式转换、无 null | 规则性优先于完备性；护栏价值 > 语言学完整性 |
| D4 | `*_after` 由写操作参数合成；E405 强制契约覆盖写操作 | 补上规范草案最大缺口，并堵住「改了数据没写不变量」 |
| D5 | 乐观锁为主、`when` 为辅；隔离级别作为 rule 声明；Heng 不实现 Outbox 投递器 | 守住「Heng 只管事务内一致性」 |
| D6 | `check` 与 `build` 分离；Rust 后端用能力受限上下文做纵深防御 | 校验器毫秒级；护栏双保险 |
| D7 | JSON 诊断 + 覆盖率 + Spec-to-Test + 失败上下文回喂 AI | AI 闭环是 Heng 的差异化本体 |
| D8 | rule 与 function 分工：function 纯计算、不得有 I/O；rule 不得被 function 调用 | 防止副作用被藏进"纯"函数，AI 也就无法偷偷绕过 effects |
| D9 | 显式 Result + `raise` + `?`，无异常；契约违反是独立的运行时失败 | 错误可穷举、AI 更容易补全分支；契约失败必须带上下文 |
| D10 | 定位表述：Heng 是**通用语言**，业务规则层是它的签名特性而非全部 | 与「像 C/Go/Rust 一样写源码、编译成可执行程序」一致；业务系统是首个战场而非能力上限 |

---

## 11. 批准后的第一批动作（不预先实施）

1. 修订 `spec-v0.1.md`：统一命名、分层表述静态/运行时检查、补 `*_after` 语义、补全诊断码表、补 E4xx。
2. 建 cargo workspace，把 `../prototype/rust-checker-prototype.md` 落成 `hengc` crate + 真实单测（M0）。
3. 把 `positioning.md` 里空的 type 表补齐。
4. 按 M1 顺序实现静态护栏与诊断。

> 本文与 `spec-v0.1.md` 的关系：本文定**决策与边界**，草案定**语法**。两者冲突处，以本文的决策为准。

---

## 12. Builder 检查（自查版）

> Pi 环境无子代理工具，故按 skill 要求，由我以「拿到这份文档就能开工的工程师」视角自查一遍。
> 结果分三堆：**已答**（本对话或现有文档已有）、**已由我定**（工程师本可自行拍定，我已拍定）、**待你**（见 §9）。

### 12.1 已由我拍定（工程师可自行决定或已被上文覆盖）

| 项 | 决定 |
|---|---|
| `context` 读取的事务时机 | context 读取发生在**事务开启之前**，产出「进入 rule 时刻」的快照；事务内的写不影响已取快照 |
| `db` / `event` 绑定名的来源 | 二者是**后端绑定层模块名**（v0.1 分别为 `db`、`event`），表与事件名来自 schema（见 Q1） |
| 事件投递协议 | Heng 只定义「同事务写入 outbox 表」，**不定义**投递协议与投递器（属宿主应用） |
| `Ref<T>` 是否进 v0.1 | **不进**。D1 已定「无引用类型」，只保留 `Id/Option/Result/List/Map` |
| 诊断消息语言 | 中文为主、诊断码英文；JSON 字段名英文（AI 消费） |
| `hengc` 分发形态 | 单二进制 + 子命令（`check`/`build`/`coverage`/`spec test`/`new`/`view`），无守护进程；LSP 放到 M4 |
| 错误类型定义位置 | `enum` 在同一 `.heng` 文件或被 import 的文件中声明，无独立 error 文件格式 |
| 项目 git 化 | 当前目录**还不是 git 仓库**，M0 第一步 `git init`（含 `.gitignore`、`rustfmt`、`clippy` 配置） |
| 契约断言在 release 的行为 | 默认**保留**（业务正确性 > 性能），可用 `HENG_ASSERT=off` 关闭 |

### 12.2 交给工程师自行权衡（已划边界，不需你拍板）

- 类型检查器：双向 + 局部 HM 标注即可，无需完整 Hindley-Milner；无用户泛型大幅降低推断复杂度。
- 增量校验：按文件 AST 哈希（blake3）+ 类型表失效传播；M0-M3 先做整项目缓存，M4 再做增量。
- 属性测试选型：Rust 侧用 `proptest`，生成物为普通 Rust 测试，不引入额外 DSL。
- 契约断言/测试生成的目录布局：`tests/` 下按 rule 名分文件。

### 12.3 一致性检查（本轮发现并已修正）

- 规范草案 §3.1 的 `ensures` 使用 `sku_after` / `res_after`，但全文未定义 after 快照来源 → 已由 D4-2 定义（编译器从写操作参数合成），并列入 §11 动作 1。
- 规范草案 §4 只列 4 条诊断码，Rust 原型已实现 8 条（含 E4xx）→ 已由 §3.4 给出 13 条总表。
- 规范草案称本语言为「业务规则语言」，与 §1.1「通用编程语言」表述冲突 → 已由 D10 统一；规范草案第 1 节措辞在批准后一并修订。
- `positioning.md` 的 type 字段表为空 → 列入 §11 动作 3。
- 现有文档目录**尚未 git 化**，不存在「设计文档需提交」的历史约束；建议 M0 起统一入库。
