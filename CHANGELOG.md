# Changelog

本项目遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### Breaking

- 多文件项目现在要求 **`pub` + `import`**：跨模块引用别模块的声明必须给它加 `pub`，并在引用方文件顶部写 `import <模块>;`（模块名 = 文件名 stem）。`demo/orders` 已升级。

### Added

- **最小 AI 修复闭环实验协议**：`crates/hengc/tests/repair_protocol.rs` 固定离线协议（`check --format json` → 初始失败信号 → 仅 impl 修复 → AST 契约指纹防篡改验收 → check/build/spec test/运行），含三个完整修复实验与削弱契约的负向验收（删 ensures / 放宽 effects / 改状态机必被拒）；机器可读记录写入 `target/repair-reports/`，协议、记录与剩余歧义见 `docs/ai-repair-protocol.md`。
- **故障注入基准与契约保证矩阵**：F01–F10 故障集纳入默认 `cargo test --workspace`（编译期 E101/E201/E301/E401/E405，运行时成功/失败 ensures、事务回滚与后端故障，以及两个负向控制）；新增 `docs/design/assurance-matrix.md`，按“编译期证明 / 运行时断言 / 契约测试 / 当前不保证”列出每条保证的锁定测试与能力空白清单。
- **失败路径契约真正执行**：`rule` / `function` 的 `result.is_err() implies ...` 不再是“暂不检查”。返回 `Result` 的 rule/function 用带标签的块形成统一结果出口，提前 `return Err`、`raise`、`or raise` 与 `on_abort` 返回都先落到出口再执行失败分支 ensures；失败分支的 `*_after` 由出口处**重读实际持久化状态**得到，不再复用写调用参数。成功分支 ensures 仍在正常返回路径执行（局部变量可见）。契约快照读取失败按后端故障语义立即失败。
- **LSP 项目级诊断接入三类程序级检查**：`service`（`E602`–`E610`）、`function`（`E701`–`E704`）与模块可见性（`E801`–`E806`、`W120`）现在在 `hengc lsp` 里也会报出，与 `hengc check` 同口径（一致性测试锁定 `code|rule|line` 集合相等）。诊断按名字归属到相关文件（漏 `import` 的 `E803` 落在引用方文件）；`W110` 需工程清单，LSP 不报。
- **`import … as` 别名与限定访问**：`import models as m;`（命名空间式导入，只能用 `m.X`；不引入未限定名）；限定访问在类型位置（`m.Qty`、`Option<m.Qty>`、`Id<m.Sku>`）、表达式（`m.OrderStatus.Placed`、`m.Doubled(x)`）与 `service` 路由（`-> m.PlaceOrder`）都可用；限定引用天然消歧（不再触发 `E804`）。新诊断 `E806_UNKNOWN_QUALIFIER`；`E805` 扩展为 import 绑定冲突（重复模块 / 重名别名 / 别名与模块名撞名）。
- **模块与可见性**：`pub` 前缀导出 `type` / `schema`（整块实体）/ `state` / `enum` / `rule` / `function`；`import <模块>;` 引入该模块的导出名。新诊断 `E801_UNKNOWN_MODULE`、`E802_PRIVATE_ACCESS`、`E803_MISSING_IMPORT`、`E804_IMPORT_CONFLICT`、`E805_DUPLICATE_MODULE`、`W120_UNUSED_IMPORT`；`hengc check` 与 `hengc build` 闸门都会报。

- **`function` 声明**：与 `rule` 并列的顶层声明，纯计算单元；可被 rule 与其它 function 调用；`contract` 支持 `requires` / `ensures`（`ensures` 里 `result` 就是返回值）。
- **纯度护栏**：`E701_IMPURE_FUNCTION`（`function` 里出现 `db.*` / `outbox` / `transaction`）、`E702_FUNCTION_CALLS_RULE`（`function` 调 rule）、`E703_FUNCTION_HAS_EFFECTS`（`function` 写 `effects` / `context` / `idempotency` 或 `contract.checks`）。
- **循环与赋值**：`while (cond) { … }`、`for i in a..b { … }`、`for x in list { … }`、`break;`、`continue;`、`x = e;`；`E704_LOOP_CONTROL_OUTSIDE_LOOP` 拦住循环外的 `break` / `continue`。
- **局部可变绑定**：生成的 Rust 绑定一律 `let mut`（Heng 源码里写不写 `mut` 都可以）。
- **区间表达式** `a..b`（词法新增 `..` token；数字字面量不再吞掉区间的小数点）。

### Changed

- `collect_db_calls` / `collect_outbox_calls` 现在也会扫描 `let` / 赋值语句的 init 值（此前只看表达式语句，`let x = db.Sku.get(..)` 会漏报 E201）。

### Fixed

- **spec 生成的契约测试播种后未 commit**：Memory 后端的 undo 日志在 commit 后才清空，此前 spec 测试播种不 commit，rule 事务回滚会把未提交的种子一并撤销，导致失败契约读到不存在的 after 行。现播种语句统一追加 commit（与 demo 的 seed 行为一致），由修复实验 f07 的 spec test 锁定。

## [0.1.0] - 2026-12-23

首个可安装的原型版本（crates.io 包名 `hengc`）。

### Added

- **语言前端与 HIR**：精炼 `type`、`schema` 实体、`enum`、`state` 状态机与合法跃迁、`rule`（`intent` / `idempotency` / `context` / `contract` / `effects` / `impl`）、`transaction` 事务块。
- **静态检查**：26 个诊断码（`E1xx`–`E6xx` / `W1xx`），覆盖非法状态跃迁、未声明副作用、事务内提前返回、契约不可验证 / 欠覆盖、`requires` 矛盾或冗余、服务路由与 rule 不一致等。
- **运行时与代码生成**：Rust 后端；内存 / SQLite / PostgreSQL 三种存储后端；乐观锁（`expected_version`）；事务与 `on_abort` 回滚；Outbox 事件入队；契约断言上下文（panic 消息带 rule / 阶段 / 快照）。
- **工程模型 `heng.toml`**：项目清单（名字、存储后端、入口形态、服务配置、源文件清单）；所有子命令支持 `--project`，也能自动发现当前目录的 `heng.toml`；`hengc new project` 生成骨架。
- **声明式服务 `service` 块**：把 rule 暴露成 HTTP 路由（方法 / 路径模板 / 显式参数绑定 / 错误变体 → 状态码映射）；路由与 rule、参数与类型、错误映射的一致性在**编译期**校验（`E602`–`E610`）。
- **零依赖 HTTP/JSON 运行时**：生成项目自带 `runtime_http`（HTTP/1.1 + JSON 解析序列化），`hengc build` 出来的程序默认启动 HTTP 服务（`entry = "auto"`）。
- **服务钩子**：`[service] middleware = "src/hooks.rs"` 预留鉴权等扩展点（用户手写 Rust，属逃生舱，不受契约保护）。
- **AI 协同闭环**：JSON 诊断、契约覆盖率（基于真实测试产物的 `// hengc-contract:` 标记）、`hengc spec test` 契约派生边界测试、`--fill` 按缺口补测、`--features proptest` 属性测试。
- **双视图与变更影响**：`hengc view`（`arch` 给人 / `impl` 给 AI，含 Mermaid 状态机与数据流）、`hengc impact`。
- **增量校验**：`hengc check` 带二进制缓存（`~/.cache/hengc`），`--stats` / `--no-cache`；增量与全量结果逐条一致。
- **LSP**：`hengc lsp`（诊断、补全、跳转、悬停、文档符号、项目索引跨文件诊断）。
- **示例**：`demo/ledger.heng`（库存预占 + 支付）、`demo/counter.heng`（持久化）、`demo/orders/`（声明式 HTTP 订单服务）；`demo/run.sh` 一键跑通全链路。

### Changed

- 运行时后端句柄从 `Rc<RefCell<dyn Backend>>` 改为 `Arc<Mutex<dyn Backend>>`（`Backend` 增加 `Send` 超界），使生成的服务能按连接并发处理请求。
- `ensures` 的 `implies` 现在按蕴含语义求值：`result.is_ok() implies X` 只在成功时断言 `X`。

### Known limitations

- 失败路径 `ensures` 的 `*_after` 只覆盖 context 里带 `*_before` 快照的实体；缺少快照的失败契约仍由 `E401` 拦截。
- 表达式层没有闭包 / 字符串插值 / 列表字面量；没有模块 `import`；没有用户自定义泛型与 trait。
- `for` 只覆盖整型区间与 `List<T>` 值，不做类型推断。
- 精炼类型在生成代码里是 `i64` 别名（`Quantity` 与 `StockQty` 在类型层不区分）；领域 ID 是真正的 newtype。
- HTTP 服务为同步模型（每连接一线程），没有 TLS、鉴权与限流（鉴权钩子已预留）。
