# 衡（Heng）语言

> **规则有衡，实现有界。**

Heng 是一门面向 **人 + AI 协同开发** 的通用编程语言。它把业务不变量、状态跃迁合法性和副作用范围写成 **编译器强制的契约**，而不是注释或口头约定：人负责 `intent` / `contract` / `effects`，AI 负责生成与迭代 `impl`，编译器负责裁判。

[![CI](https://github.com/gx1727/heng/actions/workflows/ci.yml/badge.svg)](https://github.com/gx1727/heng/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.98%2B-orange.svg)](#开发)

[English](README.en.md) · [设计总纲](docs/design/overview.md) · [v0.1 语言规范草案](docs/design/spec-v0.1.md) · [实现计划](docs/plans/)

> **状态：v0.1 原型。** M0–M4 全部完成（见 [状态与路线图](#状态与路线图)）。使用说明见 [使用手册](docs/guide.md)。

## 为什么是 Heng

AI 写代码的瓶颈，已经从「能不能写出来」变成「写出来的东西敢不敢上」。Heng 的取舍是：

- **主要护栏从内存安全转向业务契约。** 不把所有权 / 借用检查作为主要护栏，改用精炼类型、契约（`requires` / `checks` / `ensures`）、`effects` 白名单与状态机。目标是让 AI 的失败模式从借用错误，换成能被编译期拦截的业务语义错误。
- **规则决定能做什么，实现决定怎么做到。** `impl` 可以由 AI 生成、反复重写；`contract` 与 `effects` 不能被悄悄放宽。
- **契约不是注释。** 欠覆盖的写操作、越界副作用、非法状态跃迁会在 `hengc check` 阶段报错；运行时契约断言会携带 `before` / `after` 上下文。
- **v0.1 后端是 Rust。** `hengc build` 生成一个可独立编译的 Rust 项目，最终产出原生可执行文件。契约与 effects 的语义定义在 HIR，Rust 只是第一个后端。

## 当前能力

当前原型已实现：

- **语言前端与 HIR**：`type` 精炼类型、`schema` 实体、`enum`、`state` 状态机与合法跃迁，以及 `rule`（`intent` / `idempotency` / `context` / `contract` / `effects` / `impl`）和 `transaction` 事务块。
- **静态检查**：规范草案中的 15 个诊断码（`E101`、`W102`、`W103`、`W104`、`E201`、`E202`、`E301`、`E401`–`E405`、`E501`–`E503`），覆盖非法跃迁、未声明副作用、事务内提前返回、契约不可验证 / 欠覆盖、`requires` 矛盾或冗余等。
- **运行时与代码生成**：Rust 后端、内存 / SQLite / PostgreSQL 三种存储后端、乐观锁（`expected_version`）、事务与 `on_abort` 回滚、Outbox 事件入队、契约断言上下文（panic 消息带 rule / 阶段 / 快照）。
- **AI 协同闭环**：`hengc new rule` 契约骨架、`hengc coverage` 契约覆盖率（基于真实测试产物的 `// hengc-contract:` 标记）、`hengc spec test` 从契约生成边界测试、`--fill` 按缺口补测、`--features proptest` 属性测试。
- **双视图与变更影响**：`hengc view`（`arch` 给人 / `impl` 给 AI，含 Mermaid 状态机与数据流）、`hengc impact`（改了某实体/状态/类型影响哪些 rule）。
- **增量校验**：`hengc check` 带二进制缓存（`~/.cache/hengc`），`--stats` / `--no-cache`；增量与全量结果逐条一致。
- **LSP**：`hengc lsp`（诊断、补全、跳转、悬停、文档符号、项目索引跨文件诊断）；项目级诊断与 `hengc check` 同口径，含 `service` / `function` / `modules` 三类程序级检查（`E602`–`E610`、`E701`–`E704`、`E801`–`E806`、`W120`）。
- **工程模型**：`heng.toml` 项目清单（名字 / 存储后端 / 入口形态 / 服务配置 / 源文件清单）；所有子命令支持 `--project`，也能自动发现当前目录的 `heng.toml`；`hengc new project` 生成骨架。
- **声明式 HTTP 服务**：`.heng` 里的 `service` 块把 rule 暴露成 HTTP 路由（方法 / 路径模板 / 显式参数绑定 / 错误变体 → 状态码映射）；路由与 rule、参数与类型、错误映射的一致性在**编译期**校验（`E602`–`E610`）；`hengc build` 出来的程序默认启动 HTTP 服务，零外部依赖。
- **`function` 与循环**：纯计算单元 `function`（可被 rule 调用、自带宽 `requires` / `ensures`；`db.*` / `transaction` / 调 rule 在编译期被 `E701`–`E703` 拦下）；语句层有 `while` / `for`（整型区间与 `List<T>`）/ `break` / `continue` 与赋值 `x = e`，局部绑定一律可变。
- **模块与可见性**：一个 `.heng` 文件 = 一个模块（模块名 = 文件名 stem）；`pub` 导出顶层声明，`import <模块>;` 声明依赖，`import <模块> as m;` 命名空间式导入（限定访问 `m.Sku` / `m.OrderStatus.Placed` / `m.Doubled(x)`）；跨模块引用私有或漏 import 在编译期被 `E801`–`E806` / `W120` 拦下。

尚未落地的能力见 [状态与路线图](#状态与路线图)。

## 快速开始

想直接看效果？一条命令跑通整条工具链（检查 → 契约 → 视图 → 编译 → 运行 → SQLite 持久化 → 契约测试 → 覆盖率）：

```bash
bash demo/run.sh
```

Demo 源码在 [`demo/ledger.heng`](demo/ledger.heng)（库存预占 + 账户扣款）与 [`demo/counter.heng`](demo/counter.heng)（持久化演示）。

环境：Rust 1.98 及以上。

```bash
git clone git@github.com:gx1727/heng.git
cd heng

# 安装到 ~/.cargo/bin（若只想临时使用，把下文的 hengc 换成 cargo run -p hengc --）
cargo install --path crates/hengc
```

```bash
# 静态检查：无输出且退出码为 0 表示通过
hengc check examples/valid_reserve_stock.heng

# 查看诊断：非法状态跃迁会给出 E101，并伴随 W103
hengc check examples/e101_invalid_transition.heng

# JSON 诊断，便于 AI 与工具消费
hengc check --format json examples/e201_undeclared_effect.heng

# 分析 requires 前提：satisfied / unsatisfiable / runtime
hengc contract examples/valid_reserve_stock.heng

# 契约覆盖率报告：哪些写操作还没有被 ensures 覆盖
hengc coverage examples/valid_reserve_stock.heng

# 生成契约骨架（不会覆盖已有文件）
hengc new rule --name ShipOrder --in examples

# 生成 Rust 项目并编译为原生二进制（默认内存后端）
hengc build --out /tmp/heng-out examples/valid_reserve_stock.heng
/tmp/heng-out/target/debug/heng_app

# SQLite 后端（首次构建会拉取 rusqlite）
hengc build --db sqlite --out /tmp/heng-sqlite examples/valid_reserve_stock.heng
HENG_DB_PATH=/tmp/heng.db /tmp/heng-sqlite/target/debug/heng_app

# PostgreSQL 后端（首次构建会拉取 postgres；连接串由 HENG_PG_URL 提供）
hengc build --db postgres --out /tmp/heng-pg examples/valid_reserve_stock.heng
HENG_PG_URL="host=localhost port=5432 user=postgres password=postgres dbname=heng" \
  /tmp/heng-pg/target/debug/heng_app

# 按覆盖率缺口补测：只生成未被已有测试覆盖的契约用例
hengc spec test --fill /tmp/heng-out/tests --out /tmp/heng-out examples/valid_reserve_stock.heng

# 双视图 / 变更影响 / LSP
hengc view examples/valid_reserve_stock.heng                 # 架构/契约视图（给人）
hengc view --mode impl examples/valid_reserve_stock.heng     # 实现/证据视图（给 AI）
hengc impact Sku examples/valid_reserve_stock.heng           # 改了 Sku 影响哪些 rule
hengc lsp                                                    # 语言服务器（stdio）
```

# 工程清单 + 声明式 HTTP 服务
hengc new project --name orders --in /tmp/orders             # 生成 heng.toml + src/main.heng
# 在 src/*.heng 里写类型与 rule，并声明 service 块：
#   service Orders { route POST /orders/{order_id}/items -> PlaceOrder {
#     path order_id: OrderId; body qty: Quantity;
#     error OutOfStock -> 409; error NotFound -> 404; } }
hengc build --project /tmp/orders/heng.toml --out /tmp/orders/out
/tmp/orders/out/target/debug/orders                        # 启动 HTTP 服务（默认 127.0.0.1:8080）
curl -X POST http://127.0.0.1:8080/orders/1/items -d '{"sku_id":"1","qty":1}'
```

完整的订单服务示例见 [`demo/orders/`](demo/orders/)：`bash demo/run.sh` 的第 11 步会真的把它跑起来。

## 命令一览

| 命令 | 作用 |
|---|---|
| `hengc check [--format text\|json] <文件>...` | 只跑前端的静态检查，不调用 cargo、不连数据库；有 error 时退出码为 1 |
| `hengc contract [--format text\|json] <文件>...` | 用类型区间静态判定 `requires` 是恒成立、永不可满足还是需运行时断言；存在不可满足前提时退出码为 1 |
| `hengc coverage [--format text\|json] [--tests <文件或目录>] <文件>...` | 输出每条 rule 的契约覆盖率与未覆盖缺口；给 `--tests` 才按真实测试产物算覆盖率 |
| `hengc build [--out <目录>] [--db memory\|sqlite\|postgres] <文件>...` | 生成 Rust 项目并执行 `cargo build`，默认输出到 `heng-out/`；默认零依赖，`--db` 才引入驱动 |
| `hengc spec test [--out <目录>] [--features proptest] [--fill <文件或目录>] <文件>...` | 从契约生成测试并跑 `cargo test`；`--fill` 只补未覆盖的契约缺口 |
| `hengc new rule --name <名字> [--in <目录>]` | 扫描目录中的 `.heng`，生成通过自身检查器（零诊断）的 rule 契约骨架；目标文件已存在时报错且不覆盖 |
| `hengc view [--mode arch\|impl] [--rule <名字>] [--tests <路径>] <文件>...` | 双视图（Markdown + Mermaid）：架构/契约视图给人，实现/证据视图给 AI |
| `hengc impact [--format text\|json] <实体\|状态\|类型> <文件>...` | 变更影响分析：哪些 rule 依赖该名字 |
| `hengc lsp` | 语言服务器（stdio，LSP 3.17 子集） |
| `hengc new project --name <名字> [--in <目录>]` | 生成工程骨架（`heng.toml` + `src/main.heng`）；已存在时报错且不覆盖 |
| 所有命令的 `[--project <heng.toml>]` | 以工程清单为输入源（源文件、后端、入口形态）；与位置参数互斥；不给时自动发现当前目录的 `heng.toml` |

## 语言一瞥

下面的片段节选并简化自 [`examples/valid_reserve_stock.heng`](examples/valid_reserve_stock.heng)：

```heng
state ReservationStatus {
  Pending;
  Reserved;
  Released;
  Consumed;

  transitions {
    Pending  -> Reserved;
    Pending  -> Released;
    Reserved -> Consumed;
    Reserved -> Released;
  }
}

rule ReserveStock(
  sku_id: SkuId,
  order_id: OrderId,
  qty: Quantity
): Result<ReservationStatus, ReserveError> {
  intent {
    "按订单与商品幂等锁定库存；在单一事务内完成扣库、预占状态跃迁与 outbox 事件入队。"
  }

  idempotency {
    key: (order_id, sku_id);
    match_fields: [qty];
    replay: return_previous_result;
  }

  context {
    sku_before: Option<Sku> = db.Sku.get(sku_id);
  }

  contract {
    requires(qty >= 1);
    checks { sku_before.is_some(); }
    ensures(result.is_ok() implies
      sku_after.available_qty == sku_before.available_qty - qty);
  }

  effects {
    write(db.Sku, by: sku_id, max_rows: 1, versioned);
    emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
  }

  impl @ai {
    // ...
  }
}
```

完整示例见 [`examples/`](examples/)。其中 `e101_*`、`e201_*`、`e301_*`、`e404_*`、`e405_*` 分别演示被静态拦截的典型错误，`malformed.heng` 演示畸形输入不会让检查器 panic。

## 仓库结构

```text
.
├── crates/hengc/           # hengc：前端、静态检查、HIR、代码生成、运行时
│   ├── src/
│   └── tests/
├── demo/                   # 一键 demo（run.sh + ledger.heng + counter.heng）
├── examples/               # .heng 示例（含错误样例）
├── docs/
│   ├── design/             # 设计总纲、v0.1 规范草案、命名与方向
│   ├── prototype/          # Rust 校验器原型代码
│   └── plans/              # 里程碑实施计划（历史过程存档）
├── Cargo.toml              # cargo workspace
├── README.en.md            # English README
└── LICENSE                 # Apache-2.0
```

## 状态与路线图

| 里程碑 | 内容 | 状态 |
|---|---|---|
| M0 地基 | cargo workspace、前端骨架、`hengc check`、初始诊断码 | 已完成 |
| M1 静态护栏 | 精炼类型、状态机、effects 白名单、契约可验证性、完整诊断码表 | 已完成 |
| M2 可执行 | HIR、Rust 后端 codegen、事务 / 乐观锁 / Outbox、内存与 SQLite 后端、原生二进制 | 已完成 |
| M3 AI 闭环 | JSON 诊断、契约覆盖率、失败上下文、契约骨架生成、Spec-to-Test、按缺口补测 | 已完成 |
| M4 体验 | 增量校验（二进制缓存）、双视图、变更影响、LSP（含项目索引） | 已完成 |
| M5 业务落地 | `heng.toml` 工程模型、声明式 `service` 块、零依赖 HTTP 服务、订单服务示例 | 已完成 |
| M6 语言能力（第一刀） | `function`（纯计算 + 纯度护栏 `E701`–`E703`）、`while` / `for` / `break` / `continue` / 赋值 / 区间、`let mut` 生成 | 已完成 |
| M6 语言能力（第二刀） | 模块与可见性：文件=模块、`pub` 导出、`import` 依赖、`E801`–`E805` / `W120` | 已完成 |
| M6 语言能力（第三刀） | `import … as` 别名与限定访问（`m.Sku` / `m.OrderStatus.Placed` / `m.Doubled(x)`）、`E806` | 已完成 |
| M6 语言能力（第四刀） | LSP 项目级诊断接入 `service` / `function` / `modules` 三类程序级检查 | 已完成 |

设计上尚未在当前原型落地的能力：`function` 声明、模块 `import`、循环 / 闭包表达式、用户自定义泛型与 trait 等；以 [设计总纲](docs/design/overview.md) 与 [v0.1 规范草案](docs/design/spec-v0.1.md) 为准。

## 开发

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI 会执行上述三项。集成测试会实际生成并编译 Rust 项目（含 SQLite 后端），首次运行需要网络拉取 `rusqlite`。

## 文档

- [使用手册](docs/guide.md)：安装、第一个程序、语言速查、命令参考、存储后端、AI 协同工作流、常见问题。
- [设计总纲](docs/design/overview.md)：做什么、不做什么，以及关键设计决策与取舍。
- [v0.1 语言规范草案](docs/design/spec-v0.1.md)：语法示例、语义约定与诊断码表。
- [命名与整体定位](docs/design/positioning.md)。
- [发展方向](docs/design/direction.md) 与 [设计方向](docs/design/design-direction.md)：为什么面向人机协同、为什么把契约作为一等公民。
- [Rust 校验器原型](docs/prototype/rust-checker-prototype.md)：`hengc` 的代码来源。
- [实现计划](docs/plans/)：各里程碑的实施计划，属于开发过程存档，文中路径与“待办”勾选状态不代表当前代码状态。
- [文档索引](docs/README.md)。

## 许可

[Apache License 2.0](LICENSE)。
