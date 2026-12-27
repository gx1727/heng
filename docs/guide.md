# Heng 使用手册

> 面向使用者的手册：从安装到跑通第一条 rule，再到命令参考、存储后端、AI 协同工作流与常见问题。
> 语言定义以 [v0.1 语言规范草案](design/spec-v0.1.md) 为准；设计取舍见 [设计总纲](design/overview.md)。

## 目录

- [0. 60 秒看效果](#0-60-秒看效果)
- [1. 安装](#1-安装)
- [2. 第一个程序](#2-第一个程序)
- [3. 语言速查](#3-语言速查)
- [4. 契约怎么写](#4-契约怎么写)
- [5. 命令参考](#5-命令参考)
- [6. 存储后端](#6-存储后端)
- [7. 运行时契约断言](#7-运行时契约断言)
- [8. AI 协同工作流](#8-ai-协同工作流)
- [9. 诊断码表](#9-诊断码表)
- [10. 双视图 / 变更影响 / LSP](#10-双视图--变更影响--lsp)
- [11. 常见问题与限制](#11-常见问题与限制)
- [12. 工程清单与 HTTP 服务](#12-工程清单与-http-服务)

---

## 0. 60 秒看效果

```bash
bash demo/run.sh
```

脚本会依次展示：静态检查 → `requires` 分类 → 架构视图 → 变更影响 → 编译成原生二进制并运行 →
SQLite 持久化（跨进程）→ 契约测试生成 → 覆盖率闭合 → 契约护栏拦截越界副作用。

Demo 源码：[`demo/ledger.heng`](../demo/ledger.heng)（库存预占 + 账户扣款）与
[`demo/counter.heng`](../demo/counter.heng)（持久化演示）。

---

## 1. 安装

环境：**Rust 1.98 及以上**（`rustc --version` 确认）。

```bash
git clone git@github.com:gx1727/heng.git
cd heng

# 安装到 ~/.cargo/bin（若只想临时使用，把下文的 hengc 换成 cargo run -p hengc --）
cargo install --path crates/hengc
```

`hengc` 是单个可执行文件，包含全部子命令（见 [§5 命令参考](#5-命令参考)）。

---

## 2. 第一个程序

新建 `hello.heng`：

```heng
type Qty = Int(min: 0);

schema {
  Sku {
    id: Int;
    qty: Int;
    version: Int;
  }
}

rule AddStock(sku_id: Int, qty: Qty): Result<Int, Int> {
  intent { "把库存加上 qty，返回新的库存量。" }

  context {
    sku_before = db.Sku.get(sku_id);
  }

  contract {
    requires(qty >= 1);
    ensures(result.is_ok() implies sku_after.qty == sku_before.qty + qty);
  }

  effects {
    read(db.Sku, by: sku_id);
    write(db.Sku, by: sku_id, max_rows: 1);
  }

  impl @ai {
    let sku = match (sku_before) {
      Some(s) => s,
      None    => return Err(0),
    };

    db.Sku.set_qty(id: sku_id, qty: sku.qty + qty);

    return Ok(sku.qty + qty);
  }
}
```

### 2.1 检查

```bash
hengc check hello.heng
```

无输出、退出码 0 = 通过。把 `effects` 里那行 `write(db.Sku, ...)` 删掉再检查：

```text
[line 33] [error] E201_UNDECLARED_EFFECT (AddStock): 写操作 db.Sku.set_qty() 未在 effects 中声明 write(db.Sku)
```

—— `impl` 里用了 `effects` 没声明的写操作，**编译期**就被拦下。

### 2.2 编译成原生二进制

```bash
hengc build --out /tmp/hello-out hello.heng
/tmp/hello-out/target/debug/heng_app
```

输出：

```text
=== Heng API 目录 ===
  type Qty
  schema Sku { id: Int, qty: Qty, version: Int }
  rule AddStock(sku_id: Int, qty: Qty)
rule AddStock => Ok(2)
Sku: [SkuRow { id: 1, qty: 2, version: 2 }]
```

`hengc build` 会生成一个**可独立编译的 Rust 项目**（`--out` 指定的目录），并调用 `cargo`：
默认后端不引入任何依赖；生成项目的 `main` 会先打印 API 目录，再按默认参数把每条 rule 跑一遍
（上面是种子 `qty=1`、`qty=1` 相加得到 2）。

---

## 3. 语言速查

一个 `.heng` 文件由若干**声明**组成：`type` / `schema` / `enum` / `state` / `rule`。

### 3.1 `type`：精炼类型、领域 ID、别名

```heng
type Qty     = Int(min: 1, max: 1_000_000);   // 精炼数值（闭区间）
type Money   = Decimal(cur: CNY, scale: 2, min: 0);
type SkuId   = Id<Sku>;                        // 领域 ID（零成本 newtype，防混传）
type Ver     = Int;                            // 别名
```

- 内置数值 / 文本：`Int`、`UInt`、`Bool`、`String`、`Bytes`、`Decimal`、`Timestamp`、`Duration`。
- 内置泛型构造器：`Option<T>`、`Result<T, E>`、`List<T>`、`Map<K, V>`、`Id<T>`。
- **精炼类型是值域保证**：参数类型为 `Int(min: 1)` 时，被调方可假设它 `≥ 1`（见 [§4.3](#43-精炼类型与-requires-的分工)）。

### 3.2 `schema`：表 / 实体字段

```heng
schema {
  Sku {
    id: Int;
    qty: Int;
    version: Int;
  }
}
```

- 实体名会生成 `XxxRow` 结构体（`Sku` → `SkuRow`）；字段 `version` 参与乐观锁。
- 字段类型可以是任意已声明的类型 / 状态 / 枚举 / schema 实体。

### 3.3 `enum`：普通枚举（错误类型等）

```heng
enum LedgerError {
  InsufficientBalance;
  InsufficientStock;
  Conflict;
}
```

### 3.4 `state`：状态机与合法跃迁

```heng
state ReservationStatus {
  Pending;
  Reserved;
  Released;

  transitions {
    Pending  -> Reserved;
    Pending  -> Released;
    Reserved -> Released;
  }
}
```

状态跃迁必须经由 `transition(...)`，目标不在 `transitions` 里会在**编译期**报 `E101`。

### 3.5 `rule`：业务规则单元

`rule` 是语言的核心构造，由六块组成：

```heng
rule ReserveStock(sku_id: SkuId, order_id: OrderId, qty: Qty): Result<ReservationStatus, LedgerError> {
  intent { "…人读：这条规则要干什么…" }          // 给人看的意图

  idempotency {                                   // 幂等键与重放策略
    key: (order_id, sku_id);
    replay: return_previous_result;
  }

  context {                                       // 只读快照（不可有副作用）
    sku_before = db.Sku.get(sku_id);
  }

  contract {                                      // 契约三段式
    requires(qty >= 1);
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies
      sku_after.available_qty == sku_before.available_qty - qty);
  }

  effects {                                       // 能力白名单：能碰什么
    read(db.Sku, by: sku_id);
    write(db.Sku, by: sku_id, max_rows: 1, versioned);
    emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
  }

  impl @ai { …实现… }                             // 可以由 AI 生成/重写的部分
}
```

关键约定：

- `idempotency` 必须声明在 `context` 之前（否则 `E403`）。
- `context` 只能读，不能写/初始化（否则 `E402`）。
- `impl` 里任何写操作/事件都必须在 `effects` 里声明（否则 `E201`）；出现 `all`/`many` 这类范围写报 `E202`。
- `effects` 声明了 `write` 但 `contract` 没有 `ensures` → 警告 `W103`。

### 3.6 `impl` 里可写的语句

```heng
let sku = match (sku_before) {          // match（分支体可以是表达式，也可以是语句）
  Some(s) => s,
  None    => return Err(LedgerError.InsufficientStock),
};

db.Sku.set_available_qty(id: sku_id, available_qty: sku.available_qty - qty)
  or raise LedgerError.Conflict;        // 失败即 raise（事务内触发回滚）

let next = sku.available_qty.checked_sub(qty) or {   // or { ... } 块
  return Err(LedgerError.InsufficientStock);
};

transaction {                            // 原子块：失败 → 回滚
  db.Sku.set_available_qty(id: sku_id, available_qty: next) or raise LedgerError.Conflict;
  outbox.enqueue(event.StockReserved(order_id, sku_id, qty)) or raise LedgerError.Conflict;
  transition(ReservationStatus.Pending, ReservationStatus.Reserved, expected_version: sku.version);
} on_abort(err) {                        // 回滚出口（缺了报 E301）
  return Err(err);
}

return Ok(ReservationStatus.Reserved);
```

单条语句语义要点：

| 写法 | 含义 |
|---|---|
| `expr or raise E` | db 调用：`Result` → `map_err` 转成 `E`；其它：`Option` → `ok_or(E)` |
| `expr or { … }` | 失败进入块（`Err`/`None`） |
| `raise E`（语句） | 在 `transaction` 内触发回滚 |
| `transaction { … } on_abort(e) { … }` | 原子块；块内**禁止 `return`**（`E301`），只允许 `raise` |
| `transition(cur, State.Variant, expected_version: v)` | 合法跃迁守卫（运行时校验 + 编译期 `E101`） |
| `db.<Entity>.<op>(name: value, …)` | 表操作；`get` 读、`set_*`/`insert` 写 |
| `outbox.enqueue(event.<Name>(…))` | outbox 入队（需在 `effects` 声明 `emit`） |
| `Ok(x)` / `Err(e)` | `Result` 构造（`Err`/`Ok` 是大写路径） |

循环与赋值（`function` 与 `rule.impl` 都能用）：

```heng
let mut acc = 0;                    // 局部绑定一律可变（`mut` 可写可不写）
while (i < n) { { ... } }           // 条件同 if 的写法
for i in 0..n { acc = acc + i; }    // 整型区间
for item in items { { ... } }       // List<T> 值
break;  continue;
acc = acc + 1;                      // 赋值语句
```

| 写法 | 含义 |
|---|---|
| `let x = e;` | 局部绑定（生成的 Rust 是 `let mut x = e;`） |
| `x = e;` | 赋值（`x` 必须是已绑定变量） |
| `while (cond) { … }` | 条件为真时反复执行 |
| `for i in a..b { … }` | 整型区间迭代（含 `a`，不含 `b`） |
| `for x in list { … }` | `List<T>` 值迭代 |
| `break;` / `continue;` | 只能在循环体内（否则 `E704`） |

### 3.7 `function`：纯计算单元

```heng
function ApplyDiscount(qty: Qty, price: Int): Result<Int, DiscountError> {
  intent { "按数量打折。" }
  contract {
    requires(qty >= 1);
    ensures(result.is_ok() implies result >= 0);   // ensures 里 `result` 就是返回值
  }
  impl {
    let mut total = price * qty;
    if (qty >= 10) { total = total - total / 10; }
    return Ok(total);
  }
}
```

约定：

- **纯计算**：`impl` 里不得有 `db.*` / `outbox` / `transaction`（`E701`）；不得调用 rule（`E702`）；不得写 `effects` / `context` / `idempotency` 块或 `contract.checks`（`E703`）。
- 可被 rule 与其它 function 调用：`let d = ApplyDiscount(qty, price);`（生成的 Rust 是 `apply_discount(...)`）。
- 契约：`requires` 在入口断言、`ensures` 在正常返回前断言；失败时 panic 消息带 `function=<名字> phase=requires|ensures`。
- function 不参与 `coverage` / `spec test` / `view`（没有 effects 与契约覆盖率概念）。

> 命名约定：大写开头是类型/枚举路径（`ReservationStatus.Reserved` → Rust `ReservationStatus::Reserved`），
> 小写开头是局部变量（`sku.available_qty` 是字段访问）。

### 3.8 模块与可见性（`pub` / `import`）

一个 `.heng` 文件 = 一个模块，模块名是文件名去扩展名（`src/models.heng` → `models`）。

```heng
// models.heng
pub type SkuId = Id<Sku>;
pub enum OrderError { OutOfStock; NotFound; }
pub state OrderStatus { Draft; Placed; transitions { Draft -> Placed; } }
pub schema { Sku { id: SkuId; available_qty: Int; } }

// rules.heng
import models;

pub rule PlaceOrder(order_id: SkuId): Result<OrderStatus, OrderError> { ... }

// service.heng
import models;
import rules;

service Orders { route POST /orders/{order_id} -> PlaceOrder { ... } }
```

规则：

| 情况 | 结果 |
|---|---|
| 在本模块里用自己声明的名字 | 合法（不需要 `pub`） |
| 跨模块用别模块的名字 | 该声明必须 `pub`，且本文件必须 `import` 那个模块 |
| 引用了别模块没 `pub` 的声明 | `E802_PRIVATE_ACCESS` |
| 引用了别模块 `pub` 的声明但没 `import` | `E803_MISSING_IMPORT` |
| 导入了两个导出同名名字的模块，或与本地声明同名 | `E804_IMPORT_CONFLICT` |
| `import` 的模块不存在 | `E801_UNKNOWN_MODULE` |
| 两个文件 stem 同名，或同一模块 import 两次 | `E805_DUPLICATE_MODULE` |
| 导入了没用到的模块 | `W120_UNUSED_IMPORT`（warn） |

**命名空间式导入（`as` 别名）**：

```heng
import models as m;        // 只能用 m.X，不引入未限定名
import rules as r;

function F(q: m.Qty): Result<m.Money, m.Err> { impl { … } }
rule R(q: m.Qty): Result<m.Money, m.Err> { impl {
    let s = m.OrderStatus.Placed;          // 限定路径并成 OrderStatus::Placed
    let d = m.Doubled(q);                  // 限定调用
    return Ok(d);
} }
service Orders { route POST /x -> r.PlaceOrder { body q: m.Quantity; } }
```

| 写法 | 未限定名可用？ | 限定访问 |
|---|---|---|
| `import models;` | 是（`Sku`） | `models.Sku` 也可用 |
| `import models as m;` | **否**（写 `Sku` 报 `E803`） | 只能用 `m.Sku` |

限定引用天然消歧（`ma.Qty` 与 `mb.Qty` 可同时出现，不报 `E804`）；前缀不是本文件 import 的模块名 / 别名 → `E806_UNKNOWN_QUALIFIER`。

约定：

- `pub` 可加在 `type` / `schema`（导出块内全部实体）/ `state` / `enum` / `rule` / `function` 前；`service` 块不加（它只是声明路由）。
- 限制：不支持选择性导入 `import m::{A, B};`、重命名导入与嵌套 `mod`。
- 模块名 = 文件名 stem：不同目录的同名文件会撞 `E805`，改名即可。
- 检查**无条件强制**：多文件项目里跨文件引用一律要 `pub` + `import`。
- 契约文本（`requires` / `ensures` / `checks`）里的名字不纳入模块可见性检查（限定前缀会被归一化剥掉）。

---

## 4. 契约怎么写

### 4.1 三段式

| 段 | 含义 | 检查时机 |
|---|---|---|
| `requires(...)` | **调用前提**——调用方必须满足 | 静态（常量）→ 否则运行时断言（入口） |
| `checks { … }` | **业务前置条件**——依赖数据，入口断言 | 运行时 |
| `ensures(result.is_ok() implies …)` | **成功后的不变量** | 运行时（提交前） |
| `ensures(result.is_err() implies …)` | **失败路径也必须守住的不变量** | 运行时 |

### 4.2 `*_before` 与 `*_after`

- `context` 里的每个绑定 `X_before` 是**进入 rule 时刻**的只读快照（编译期被克隆一份，实现里随便用）。
- `X_after.<field>` 的值**由编译器从写调用的同名具名参数合成**：

```heng
db.Sku.set_available_qty(id: sku_id, available_qty: next_qty)   // 参数 available_qty
ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty)
```

其中 `sku_after.available_qty` 即 `next_qty`。规则：

- `ensures` 引用了 `X_after` 但 `impl` 没有对实体 `X` 的写操作 → **`E405`**（after 值无从合成）。
- 引用了 `X_after.field`，但写调用的具名参数里没有 `field` → **`E401`**（不可验证）。
- 失败路径（`result.is_err()`）的 `ensures` 没有引用任何 `*_before` → **`E401`**。

### 4.3 精炼类型与 `requires` 的分工

- **精炼类型 = 全域不变量**：任何该类型的值都满足（如 `Int(min: 1)`）。
- **`requires` = 本次调用的额外前提**：入口做运行时断言。

于是 `hengc contract` 能静态分类每条 `requires`：

```bash
$ hengc contract demo/ledger.heng
ReserveStock | requires(qty >= 1) | runtime (line 77)
PayOrder     | requires(amount >= 1) | runtime (line 135)
```

| 判定 | 含义 | 诊断 |
|---|---|---|
| `satisfied` | 被参数类型区间**完全蕴含**（冗余前提） | `W104` 警告 |
| `unsatisfiable` | 与类型区间**矛盾**（前提永不成立） | `E404` 错误（退出码 1） |
| `runtime` | 静态不可判定 → 运行时断言 | 无 |

---

## 5. 命令参考

| 命令 | 作用 | 退出码 |
|---|---|---|
| `hengc check [--format text\|json] [--no-cache] [--stats] <文件>...` | 纯前端静态检查（不调 cargo、不连库） | 0 通过 / 1 有 error / 2 用法错误 |
| `hengc contract [--format text\|json] <文件>...` | `requires` 前提分类 | 0 / 1（存在 unsatisfiable）/ 2 |
| `hengc coverage [--format text\|json] [--tests <文件或目录>] <文件>...` | 契约覆盖率报告（给 `--tests` 才算真实覆盖率） | 0 / 2 |
| `hengc build [--out <目录>] [--db memory\|sqlite\|postgres] <文件>...` | 生成 Rust 项目并 `cargo build`，产出原生二进制 | 0 / 1（生成代码编译失败）/ 2 |
| `hengc spec test [--out <目录>] [--features proptest] [--fill <文件或目录>] <文件>...` | 从契约生成测试并跑 `cargo test`（需先 `build`） | 0 / 1（测试失败）/ 2 |
| `hengc new rule --name <名字> [--in <目录>]` | 生成零诊断的 rule 契约骨架（不覆盖已有文件） | 0 / 2 |
| `hengc view [--mode arch\|impl] [--rule <名字>] [--tests <路径>] <文件>...` | 双视图（Markdown + Mermaid） | 0 / 2 |
| `hengc impact <实体\|状态\|类型> [--format text\|json] <文件>...` | 变更影响分析 | 0 / 2 |
| `hengc lsp` | 语言服务器（stdio） | 0（exit 通知后） |

### 5.1 `check`

```bash
hengc check a.heng b.heng        # 文本输出
hengc check --format json a.heng # JSON（字段：code / severity / rule / line / message）
hengc check --stats a.heng       # stderr 附带「文件数、缓存命中、重算数、耗时」
hengc check --no-cache a.heng    # 关闭增量缓存
```

- 无参数时递归检查当前目录下的 `*.heng`。
- **选项（`--format` / `--out` / `--db` 等）要写在位置参数之前**（如 `hengc impact --format json Sku app.heng`）。
- 诊断**确定性排序**（line → code → rule → message），同一输入输出逐字节一致。
- 缓存位于 `~/.cache/hengc/<项目路径哈希>/cache.hgc`（二进制）。**增量结果与全量逐条相同**。

### 5.2 `contract`

```bash
hengc contract demo/ledger.heng
hengc contract --format json demo/ledger.heng
```

### 5.3 `coverage`

```bash
hengc coverage demo/ledger.heng                  # 静态可判定的部分（写覆盖）+ 未覆盖提示
hengc coverage --tests /tmp/out/tests demo/ledger.heng   # 按真实测试产物计算 requires/跃迁覆盖率
```

- `--tests` 可给**文件或目录**（目录会聚合所有 `.rs`）。
- 输出的 `uncovered` 每项都直接给出「补一个用例：`// hengc-contract: …`」。
- 不传 `--tests` 时不会谎报：`requires_covered` 一律 0。

### 5.4 `build`

```bash
hengc build --out /tmp/out hello.heng                     # 内存后端（默认，零依赖）
hengc build --db sqlite   --out /tmp/out hello.heng       # SQLite（rusqlite，bundled）
hengc build --db postgres --out /tmp/out hello.heng       # PostgreSQL（postgres 0.19）
```

- 默认输出目录 `heng-out/`；产物在 `<out>/target/debug/heng_app`。
- 生成项目结构：`src/lib.rs`（`pub mod app; pub mod runtime;` + 可选后端）、`src/main.rs`、`src/app.rs`、
  `src/runtime.rs`（+ `runtime_sqlite.rs` / `runtime_pg.rs`）。
- 构建优先 `cargo --offline`，失败再联网。

### 5.5 `spec test`

```bash
# 先在 build 出的项目上从契约生成测试并运行
hengc spec test --out /tmp/out hello.heng

# 只补缺口：读已有测试，只生成未被覆盖的契约用例
hengc spec test --fill /tmp/out/tests --out /tmp/out hello.heng

# 可选属性测试（需要 proptest）
hengc spec test --features proptest --out /tmp/out hello.heng
```

生成的测试位于 `<out>/tests/spec_generated.rs`，包含：
参数边界用例、`requires` 越界（`#[should_panic]`）、状态跃迁用例；
每个用例带 `// hengc-contract: <标记>` 注释（供 `coverage --tests` 统计）。
`--fill` 是幂等的：缺口补完之后再跑不会生成任何用例。

### 5.6 `new rule`

```bash
hengc new rule --name ShipOrder --in examples
```

生成 `examples/ShipOrder.heng`：带 `intent` / `idempotency` / `context` / `contract` / `effects` / `impl` 骨架与 TODO 注释，
**通过自身检查器零诊断**；文件已存在时报错且不覆盖。模板末尾会附上目录里可用的类型与 schema 清单。

### 5.7 `view` / `impact` / `lsp`

见 [§10](#10-双视图--变更影响--lsp)。

---

## 6. 存储后端

| `--db` | 驱动 | 环境变量 | 说明 |
|---|---|---|---|
| `memory`（默认） | 无（零依赖） | — | 进程内；事务靠 undo 日志回滚 |
| `sqlite` | `rusqlite`（bundled） | `HENG_DB_PATH`（默认 `heng.db`） | 文件持久化；`BEGIN`/`COMMIT`/`ROLLBACK`；`UPDATE … WHERE id = ? AND version = ?` |
| `postgres` | `postgres = "0.19"` | `HENG_PG_URL`（默认 `host=localhost port=55432 user=postgres password=heng dbname=heng` 的本地 demo 值） | 真 PG 类型（BIGINT / TEXT / BOOLEAN） |

```bash
# SQLite
hengc build --db sqlite --out /tmp/out hello.heng
HENG_DB_PATH=/tmp/heng.db /tmp/out/target/debug/heng_app

# PostgreSQL
hengc build --db postgres --out /tmp/out hello.heng
HENG_PG_URL="host=localhost port=5432 user=postgres password=postgres dbname=heng" \
  /tmp/out/target/debug/heng_app
```

- 首次 `--db sqlite` / `--db postgres` 构建会拉取驱动依赖（需要网络；`rusqlite` 下载后离线可编译）。
- 三种后端共享同一套 `Backend` 抽象：`get / insert / update / rows / begin / commit / rollback`。
- 乐观锁：`update` 传 `expected_version`；版本不符 → `DbError::Conflict`。
- `TableSchema` 的列带类型（`ColumnTy::BigInt / Text / Bool`）——SQLite 忽略它，PostgreSQL 用它建真列。

---

## 7. 运行时契约断言

契约断言失败会 `panic`，**消息里带上下文**（rule 名、阶段、快照 / 参数），可以直接喂回 AI：

```text
契约被违反: check violated: acct_before.balance >= amount
| 上下文: rule=PayOrder phase=checks before=Some(AccountRow { id: AccountId(1), balance: 0, version: 2 })
```

```text
契约被违反: requires violated: qty >= 100 | 上下文: rule=R phase=requires params=1
```

- `requires` 阶段：上下文含 `params=…`。
- `checks` / `ensures` 阶段：上下文含 `before=…`（`context` 绑定的快照）。
- 在 `transaction` 里 `raise` 会回滚：事务内做过的写入被撤销后再走 `on_abort`。
- 失败路径（`result.is_err() implies …`）的 `ensures` 在返回前执行，`*_after` 取出口处重读的实际状态。

### 7.1 故障注入基准与保证矩阵

仓库内置 F01–F10 故障注入基准（编译期 F01–F04、运行时 F05–F08、负向控制 F09–F10），
默认随 `cargo test --workspace` 运行，无需外部服务。反向测试断言具体诊断码或契约阶段，
每个核心保证都有合法控制实现。

```bash
cargo test -p hengc --test build_cmd       # 编译期故障（E101/E201/E301/E401/E405）
cargo test -p hengc --test build_behavior  # 运行时故障与控制（F05–F10）
```

每条保证的锁定测试、运行方式与“当前不保证”的能力空白清单见
[契约保证矩阵](design/assurance-matrix.md)。真实 PostgreSQL 连接验证需显式配置
`HENG_PG_URL`，未配置时明确标记未执行。

基于该基准的最小 AI 修复闭环（离线实验协议、契约防篡改验收、三个修复记录）
见 [AI 修复实验协议](ai-repair-protocol.md)。

---

## 8. AI 协同工作流

推荐循环（人的部分是 `intent` / `contract` / `effects`，AI 的部分是 `impl`）：

```bash
# 1) 契约先行：生成骨架
hengc new rule --name ReserveStock --in myproj/

# 2) 人补齐 intent / contract / effects；AI 写 impl @ai

# 3) 快速反馈（毫秒级，AI 高频调用；JSON 便于工具消费）
hengc check --format json myproj/ReserveStock.heng

# 4) 静态分析契约前提
hengc contract myproj/ReserveStock.heng

# 5) 编译 + 跑
hengc build --out /tmp/out myproj/*.heng
/tmp/out/target/debug/heng_app

# 6) 从契约生成测试并运行
hengc spec test --out /tmp/out myproj/*.heng

# 7) 覆盖率：还有哪些契约没被测到
hengc coverage --tests /tmp/out/tests myproj/*.heng

# 8) 只补缺口
hengc spec test --fill /tmp/out/tests --out /tmp/out myproj/*.heng
```

- 所有会输出「结果」的命令都支持 `--format json`（`check` / `contract` / `coverage` / `impact`）。
- 诊断消息为中文、诊断码为英文；JSON 字段名英文。
- 契约断言失败时 panic 带上下文（见 §7），可直接作为 AI 的下一轮输入。

---

## 9. 诊断码表

| 码 | 级别 | 触发条件 | 纠正方向 |
|---|---|---|---|
| `E101_INVALID_TRANSITION` | ERROR | `transition` 目标不在 `state.transitions` 合法集合 | 修正目标状态或补声明 |
| `W102_MISSING_CONCURRENCY_GUARD` | WARN | `transition` 缺 `expected_version` 或 `when` 守卫 | 补并发守卫 |
| `W103_MISSING_ENSURES` | WARN | 声明了 `write` 效果但 `contract` 缺 `ensures` | 补写后不变量 |
| `W104_REQUIRES_REDUNDANT` | WARN | `requires` 被参数类型区间完全蕴含 | 删冗余前提或用更强类型 |
| `E201_UNDECLARED_EFFECT` | ERROR | 用了 `effects` 没声明的读/写/事件 | 在 `effects` 中声明 |
| `E202_EFFECT_SCOPE_EXCEEDED` | ERROR | `all` / `many` 等范围写操作 | 收敛为单行/受控写 |
| `E301_UNSAFE_TRANSACTION_EXIT` | ERROR | `transaction` 块内 `return`，或缺 `on_abort` | 改用 `raise` + 补 `on_abort` |
| `E401_CONTRACT_UNVERIFIABLE` | ERROR | `ensures` 的 after 字段无法合成 / 失败路径未保持 before | 对齐写调用参数；保留 `*_before` |
| `E402_CONTEXT_SIDE_EFFECT` | ERROR | `context` 中出现写/初始化操作 | context 只做只读快照 |
| `E403_IDEMPOTENCY_ORDER` | ERROR | `idempotency` 位置/`key`/`replay` 不合法 | 提前声明、key 在签名内、`replay: return_previous_result` |
| `E404_REQUIRES_UNSATISFIABLE` | ERROR | `requires` 与类型区间矛盾，永不成立 | 修正前提或放宽类型 |
| `E405_AFTER_SNAPSHOT_MISSING` | ERROR | `ensures` 引用的 `*_after` 没有对应写操作 | 补写操作或删该 ensures |
| `E501_TYPE_MISMATCH` | ERROR | 类型别名指向未知类型 | 修正别名目标 |
| `E502_REFINEMENT_VIOLATION` | ERROR | 字面量默认值违反精炼约束 | 修正默认值或放宽约束 |
| `E503_UNDECLARED_NAME` | ERROR | 引用了未声明的类型 / 实体 / 名称 | 补齐声明 |
| `E601_PROJECT_INVALID` | ERROR | `heng.toml` 未知配置项 / 缺必填 / 源文件不存在 | 按清单格式修正 `heng.toml` |
| `E602_INVALID_ROUTE` | ERROR | 路由方法不在 GET/POST/PUT/PATCH/DELETE 或路径模板不合法 | 改正方法名与路径 |
| `E603_PARAM_BINDING_INVALID` | ERROR | 参数未绑定 / 重复绑定 / 类型不一致 / 路径无占位符 | 补齐 `path` `query` `body` 绑定 |
| `E604_UNKNOWN_RULE` | ERROR | 路由引用了不存在的 rule | 改正 rule 名或补声明 |
| `E605_DUPLICATE_ROUTE` | ERROR | 同一 service 内重复的「方法 + 路径」 | 删重复路由或改路径 |
| `E606_RULE_ROUTED_TWICE` | ERROR | 一条 rule 被多条路由引用 | 合并路由或拆 rule |
| `E607_ERROR_VARIANT_UNMAPPED` | ERROR | rule 会返回的错误变体缺状态码映射（或映射指向不存在的变体） | 补 `error <变体> -> <状态码>;` |
| `E608_INVALID_STATUS` | ERROR | 状态码不在 200/201/204/4xx/5xx | 改成合法状态码 |
| `E609_ERROR_MAPPING_ON_NON_RESULT` | ERROR | 非 `Result` 返回的 rule 写了错误映射 | 删映射或让 rule 返回 `Result` |
| `E610_PARAM_TYPE_NOT_BINDABLE` | ERROR | rule 参数类型无法从 HTTP 绑定 | 换可绑定类型 |
| `W110_SERVICE_ENTRY_IS_DEMO` | WARN | 有 `service` 块但 `entry = "demo"` | 把 `entry` 改成 `auto` |
| `E701_IMPURE_FUNCTION` | ERROR | `function` 里出现 `db.*` / `outbox` / `transaction` | 把副作用移到 rule |
| `E702_FUNCTION_CALLS_RULE` | ERROR | `function` 调用了 rule | 反向依赖或把逻辑提成 function |
| `E703_FUNCTION_HAS_EFFECTS` | ERROR | `function` 写了 `effects` / `context` / `idempotency` 或 `contract.checks` | 删掉这些块，改用 `requires`/`ensures` |
| `E704_LOOP_CONTROL_OUTSIDE_LOOP` | ERROR | `break` / `continue` 在循环外 | 移到 `while` / `for` 内 |
| `E801_UNKNOWN_MODULE` | ERROR | `import <模块>;` 找不到同名文件 | 改正模块名或加入 `[sources].files` |
| `E802_PRIVATE_ACCESS` | ERROR | 引用了别模块里没有 `pub` 的声明 | 给声明加 `pub`，或留在本模块内 |
| `E803_MISSING_IMPORT` | ERROR | 引用别模块导出的名字但没 `import` | 顶部补 `import <模块>;` |
| `E804_IMPORT_CONFLICT` | ERROR | 两个被导入模块导出同名名字 / 与本地声明同名 | 只导一个或改名 |
| `E805_DUPLICATE_MODULE` | ERROR | 两个文件 stem 同名 / 同一模块 import 两次 | 改名文件 / 删重复 import |
| `W120_UNUSED_IMPORT` | WARN | 导入了模块但没用到它的导出名 | 删掉该 import |
| `E806_UNKNOWN_QUALIFIER` | ERROR | 限定访问 `q.X` 的前缀不是本文件 import 的模块名或别名 | 顶部补 `import <模块> as q;` 或改正前缀 |

**检查时机分层**（哪些是编译期、哪些是运行时）：

- **编译期**（`hengc check`）：上表全部诊断码 + effects 白名单 + 跃迁合法性 + 事务结构 + requires 分类 + 类型。
- **运行时**（生成的代码里）：`requires`（runtime 类）、`checks`、`ensures` 断言；`transition` 守卫；乐观锁。

---

## 10. 双视图 / 变更影响 / LSP

### 10.1 `hengc view`：两种读法

```bash
hengc view demo/ledger.heng               # 架构/契约视图（给人）：意图、签名、状态机、契约、effects、数据流、风险标记
hengc view --mode impl demo/ledger.heng   # 实现/证据视图（给 AI）：实现要点、触达数据、覆盖率证据、未覆盖项
hengc view --rule ReserveStock demo/ledger.heng   # 只看一条 rule
```

- 架构视图**不含实现代码**（`impl` 只以数据流/契约摘要出现），并且内嵌 Mermaid 图（`stateDiagram-v2` / `flowchart`）。
- 风险标记与 `coverage` 报告同源（未覆盖的写操作 / 未测的 requires / 未测的跃迁）。
- `--tests <路径>` 可给 impl 视图提供覆盖率证据。

### 10.2 `hengc impact`：改了某名字影响谁

```bash
hengc impact Sku demo/ledger.heng
# 变更 Sku 的影响范围：
#   ReserveStock ← 读取 db.Sku、写入 db.Sku

hengc impact --format json SkuId demo/ledger.heng
```

按实体的读写、状态跃迁、参数类型引用，列出受影响的 rule 与原因。

### 10.3 `hengc lsp`：编辑器集成

```bash
hengc lsp     # JSON-RPC over stdio（LSP 3.17 子集）
```

支持能力：`textDocument/publishDiagnostics`（含跨文件检查）、`completion`（关键字 + 项目符号）、
`definition`（跳到类型/状态/schema/rule 声明）、`hover`（rule 显示契约摘要）、`documentSymbol`（大纲）。
`initialize` 时按 `rootUri` 扫描 `.heng` 建立项目索引；文档变更后重算并推送所有已打开文档的诊断。

诊断与 `hengc check` 同口径——包括三类**程序级检查**：
- `service` 路由检查（`E602`–`E610`）；
- `function` 纯度与循环控制（`E701`–`E704`）；
- 模块可见性（`E801`–`E806`、`W120`）。

约定与限制：
- 诊断按名字归属到相关文件（例如漏 `import` 的 `E803` 落在**引用方**文件）；`E604`（路由指向不存在的 rule）没有归属线索时回退到第一个文件。
- `W110_SERVICE_ENTRY_IS_DEMO` 依赖工程的 `entry` 模式，LSP 没有 `heng.toml` 上下文 → 不报（CLI 项目模式会报）。
- 补全 / 跳转 / 悬停目前只覆盖类型、状态、schema、rule；function 与模块名暂不支持。

---

## 11. 常见问题与限制

**Q：生成的 `heng_app` 为什么只打印 API 目录并跑一遍 rule？**
A：v0.1 的生成入口是「演示入口」（`print_api()` + `run_demo()`）：种一行默认数据，按默认参数调每条 rule。
它用来展示「源码 → 编译 → 契约断言 → 事务 → 存储」的完整链路；要作为业务服务使用还需要自定义入口（后续版本）。

**Q：为什么 `ensures` 里的 `sku_after.field` 老报 E405 / E401？**
A：`*_after` 的值是从**写调用的具名参数**合成的。写调用里没有同名参数（如
`set_available_qty(available_qty: x)` 的 `available_qty`）就会报 E401；连写操作都没有就是 E405。

**Q：`requires` 为什么和类型约束报 W104 冗余？**
A：精炼类型是**值域保证**。`type Q = Int(min: 1)` 已经保证 `q >= 1`，再写 `requires(q >= 1)` 就是冗余。
要么删掉算是，要么把类型放宽（如 `Int(min: 0)`）让 requires 成为「本次调用的额外前提」。

**Q：`hengc check` 的缓存会让我看到旧诊断吗？**
A：不会。缓存按「文件内容哈希」命中，且**增量结果与全量逐条相同**（有测试锁定）。也可以用 `--no-cache`。
缓存目录 `~/.cache/hengc/<项目哈希>/cache.hgc` 可随时删除。

**Q：`spec test` 报「没有 Cargo.toml」？**
A：`spec test` 在 `hengc build` 生成的项目里工作。先 `hengc build --out <目录> …`，再对同一 `--out` 跑 `spec test`。

**Q：为什么生成的程序现在默认启动 HTTP 服务？**
A：因为工程里有 `service` 块时，`entry = "auto"` 会生成 HTTP 服务入口（监听 `HENG_HOST`/`HENG_PORT`）。
想回到演示入口，把 `heng.toml` 的 `entry` 改成 `demo`；想完全自己写入口，改成 `custom` 并在工程根放 `custom_main.rs`。

**当前语言限制（v0.1）**

- 表达式层：循环与赋值已可用（`while` / `for` / `break` / `continue` / `x = e` / `a..b`）；没有闭包、字符串插值、列表字面量。
- `for` 只覆盖「整型区间」与 `List<T>` 值，不做类型推断（迭代不可迭代的值由 Rust 编译器报错）。
- `function` 的 `ensures` 只覆盖正常返回路径（早退的 `return` 不检查，与 rule 一致）。
- 没有用户自定义泛型函数 / trait（只有内置泛型构造器 `Option`/`Result`/`List`/`Map`/`Id`）。
- 模块支持 `import <模块>;` 与 `import <模块> as <别名>;`（限定访问 `m.Sku` / `m.OrderStatus.Placed` / `m.Doubled(x)`）；没有选择性导入（`::{A,B}`）、重命名导入与嵌套 `mod`；模块名 = 文件名 stem。
- 精炼类型在生成代码里是 `i64` 别名（`Quantity` 与 `StockQty` 在类型层不区分）；领域 ID 是真正的 newtype。
- `transition(...)` 的目标状态请写**限定名**（`State.Variant`）——契约标记按 `State.Variant` 匹配。

---

## 12. 工程清单与 HTTP 服务

### 12.1 `heng.toml`：工程清单

一个 Heng 工程由 `heng.toml` 描述：

```toml
[project]
name = "orders"      # 生成的项目名（crate 名）
db = "memory"        # memory | sqlite | postgres
entry = "auto"       # auto | demo | custom

[service]
host = "127.0.0.1"
port = 8080
# middleware = "src/hooks.rs"   # 可选：鉴权等扩展点（用户手写 Rust）

[sources]
files = ["src/models.heng", "src/rules.heng", "src/service.heng"]
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `[project].name` | 是 | 工程名，同时是生成项目的包名 |
| `[project].db` | 否 | 存储后端，默认 `memory` |
| `[project].entry` | 否 | `auto`（有 `service` 块就起 HTTP 服务）/ `demo`（演示入口）/ `custom`（用你自己的 `custom_main.rs`） |
| `[service].host` / `.port` | 否 | 服务监听地址，默认 `127.0.0.1:8080`；环境变量 `HENG_HOST` / `HENG_PORT` 优先 |
| `[service].middleware` | 否 | 钩子文件路径（相对工程根），见 12.4 |
| `[sources].files` | 是 | 源文件清单，顺序即声明顺序 |

用法：

```bash
hengc new project --name orders --in /tmp/orders   # 生成骨架
hengc check  --project /tmp/orders/heng.toml       # 以工程为输入
hengc build  --project /tmp/orders/heng.toml --out /tmp/orders/out
```

`--project` 与位置参数（文件路径）**互斥**；两者都不给时，`hengc` 会在当前目录（及上级，最多 5 层）自动寻找 `heng.toml`。

### 12.2 `service` 块：把 rule 变成 HTTP 路由

```heng
service Orders {
  route POST /orders/{order_id}/items -> PlaceOrder as OrderStatus {
    path order_id: OrderId;     // 路径占位符
    body  sku_id: SkuId;         // 请求体字段
    body  qty: Quantity;
    error OutOfStock -> 409;     // 错误变体 → HTTP 状态码
    error NotFound -> 404;
    error AlreadyCancelled -> 409;
  }

  route GET /orders/{order_id} -> GetOrder as OrderStatus {
    path order_id: OrderId;
    error NotFound -> 404;
  }
}
```

规则：

- **路由与 rule 一一对应**：一条 rule 至多被一条路由引用（`E606`）；路由引用的 rule 必须存在（`E604`）。
- **参数必须显式绑定**：`path` / `query` / `body` 三选一；路径占位符 `{name}` 本身就是一种 `path` 绑定。rule 的每个参数都要有且只有一个来源（`E603`）。
- **只支持可从 HTTP 绑定的类型**：标量、`Id<T>`、枚举、以及它们的 `Option<>`（`E610`）。
- **错误变体必须映射**：rule 实际会返回的每个错误变体都要有 `error <变体> -> <状态码>`（`E607`）；状态码只允许 200 / 201 / 204 / 4xx / 5xx（`E608`）。
- **编译期校验**：`hengc check` 会报出 `E602`–`E610`；`hengc build` 在生成代码前先跑这些检查，有错就不生成。

### 12.3 运行时行为

| 情况 | 状态码 | 响应体 |
|---|---|---|
| 成功 | 200 | 结果的 JSON（`Id<T>` 是字符串，枚举 / 状态是变体名） |
| 参数缺失 / 类型不对 / 请求体不是 JSON | 400 | `{"error":{"code":"BadRequest","message":"..."}}` |
| 违反精炼类型取值域（如 `Int(min: 1)` 收到 0） | 422 | `{"error":{"code":"RefinementViolation",...}}` |
| rule 返回错误 | 映射的状态码 | `{"error":{"code":"<变体名>",...}}` |
| `checks` 违约 | 409 | `{"error":{"code":"ContractViolation",...}}` |
| `ensures` 违约（实现跑偏） | 500 | 同上，附带 before / after 上下文 |
| 路由不存在 / 方法不匹配 | 404 | `{"error":{"code":"NotFound",...}}` |

错误体形状统一为 `{"error": {"code": ..., "message": ..., "context": ...}}`，`context` 只在契约违约时出现。

### 12.4 服务钩子（鉴权预留）

在 `heng.toml` 里写 `middleware = "src/hooks.rs"`，并实现：

```rust
// src/hooks.rs（用户手写；属逃生舱，不受契约保护）
use orders::runtime_http::{Request, Response};

pub fn before_request(req: &Request) -> Option<Response> {
    if req.query_param("token").is_none() {
        return Some(Response::json(401, "{"error":{"code":"Unauthorized"}}".into()));
    }
    None // 放行
}
```

钩子在**匹配到路由之后、调用 rule 之前**执行；返回 `Some(response)` 就直接应答。

### 12.5 已知限制

- 失败路径的 `ensures`（`result.is_err() implies ...`）暂不检查：失败路径是早退，断言点不可达。
- HTTP 服务是同步模型（每连接一线程），没有 TLS、限流与请求追踪。
- 一次只能启动一个 service 块；一条 rule 至多一条路由。

---

## 13. 仓库结构与开发

```text
.
├── crates/hengc/           # hengc：前端、静态检查、HIR、代码生成、运行时
│   ├── src/
│   │   ├── lexer.rs  ast.rs  parser.rs  expr.rs  hir.rs  facts.rs
│   │   ├── checks/       # 静态检查（effects/transaction/state/contract/idempotency/requires）
│   │   ├── analysis/     # requires 蕴含分析（区间判定）
│   │   ├── codegen.rs    # HIR → Rust 源码
│   │   ├── runtime.rs    # 生成项目里内嵌的运行时（Backend / Table / 断言）
│   │   ├── runtime_sqlite.rs / runtime_pg.rs
│   │   ├── cache.rs cache_codec.rs   # 二进制增量缓存
│   │   ├── coverage.rs  spectest.rs  template.rs  view.rs  lsp/
│   │   └── main.rs       # CLI
│   └── tests/
├── demo/                   # demo/run.sh + ledger.heng + counter.heng
├── examples/               # .heng 示例（含错误样例）
├── docs/
│   ├── guide.md            # 本手册
│   ├── design/             # 设计总纲、v0.1 规范草案等
│   └── plans/              # 里程碑实施计划（历史存档）
└── README.md / README.en.md
```

开发：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

集成测试会实际生成并编译 Rust 项目（含 SQLite 后端）；PostgreSQL 后端测试需要设置 `HENG_PG_URL`，
未设置时自动跳过。
