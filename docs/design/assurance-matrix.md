# 契约保证矩阵与故障注入基准

本文档回答一个问题：**Heng 当前到底保证什么，以及每条保证由哪个测试锁定。**

保证分四层：编译期证明、运行时断言、契约测试（故障注入基准）、当前不保证。
矩阵只描述已由测试锁定的行为；测试生成不等于测试已执行，下表中的每一项都对应默认
`cargo test --workspace` 中真实运行的测试。

## 1. 运行方式

```bash
cargo test --workspace        # 故障基准与全部回归，默认 CI 入口，无外部服务依赖
cargo test -p hengc --test build_cmd       # 编译期故障（F01–F04）
cargo test -p hengc --test build_behavior  # 运行时故障与控制（F05–F10）
```

真实 PostgreSQL 连接验证是**条件执行**：设置 `HENG_PG_URL` 后运行
`cargo test -p hengc --test build_postgres_e2e -- --nocapture` 才会连接真实数据库；
未设置时测试明确打印“未执行连接验证”并跳过，**不得据此宣称 PostgreSQL 运行时已被验证**
（生成项目的编译验证始终执行）。

## 2. 保证分层

### 2.1 编译期证明（`check` 与 `build` 同一闸门）

`check` 和 `build` 复用同一完整诊断入口；以下任一错误都会让 `build` 在代码生成、
写文件之前以退出码 1 失败，且不写 `Cargo.toml`、`src/app.rs` 或二进制。

| 保证 | 诊断码 |
|---|---|
| 非法状态转换被拒绝 | `E101_INVALID_TRANSITION` |
| 未声明的数据库读写被拒绝 | `E201_UNDECLARED_EFFECT` |
| 事务内直接 `return` 等不安全退出被拒绝 | `E301_UNSAFE_TRANSACTION_EXIT` |
| 失败路径未保持 `*_before` 快照、after 字段无法由写参数合成 | `E401_CONTRACT_UNVERIFIABLE` |
| after 引用没有写操作支撑 | `E405_AFTER_SNAPSHOT_MISSING` |

### 2.2 运行时断言（生成程序内执行）

| 保证 | 机制 |
|---|---|
| `requires` / `checks` 前置条件 | 进入 impl 前断言，失败带 rule 与阶段上下文 |
| 成功路径写后状态 | 成功分支 `ensures`，after 由写参数合成，在正常返回路径断言 |
| 失败路径状态保持 | 失败分支 `ensures`，after 在统一出口**重读实际持久化状态**，覆盖提前 `return Err`、`raise`、`on_abort` 返回；前状态不存在时视为空真 |
| `raise` 后事务回滚 | 事务闭包 `raise` → rollback → `on_abort` → 失败契约验证回滚后实际状态 |
| begin/commit/rollback 后端故障 | 显式失败并保留 rule、阶段与后端错误；rollback 失败同时保留原业务错误；**不误报业务成功** |
| 契约快照读取失败 | 带 rule 上下文立即失败，不静默跳过 |

### 2.3 契约测试：F01–F10 故障注入基准

每个故障都是独立、最小、可重复的测试；反向测试断言**具体诊断码或契约阶段**，
不是“任意 panic 都算捕获”。每个核心保证都有合法控制实现，排除夹具本身不可构建或正常行为被误伤。

| 编号 | 注入缺陷 | 发现层级 | 期望信号 | 锁定测试 |
|---|---|---|---|---|
| F01 | 未声明的数据库写 | 编译期 | check/build 均报 `E201` | `build_cmd.rs::build_rejects_static_errors_before_writing_project`（undeclared-effect） |
| F02 | 非法状态转换 | 编译期 | check/build 均报 `E101` | 同上（invalid-transition） |
| F03 | 事务内不安全退出 | 编译期 | check/build 均报 `E301` | 同上（unsafe-transaction-exit） |
| F04 | 不可验证 / 欠覆盖契约 | 编译期 | check/build 均报 `E401` / `E405` | 同上（unverifiable-contract、after-without-write） |
| F05 | 成功路径写后状态错误 | 运行时 | 成功分支 `ensures violated`，含契约文本 | `build_behavior.rs::success_ensures_detects_wrong_written_state` |
| F06 | 提前 Err 破坏状态保持 | 运行时 | 错误分支 `ensures violated` | `build_behavior.rs::early_error_return_enforces_error_ensures`、`function_error_return_enforces_error_ensures` |
| F07 | `raise` 后未恢复事务前状态 | 运行时 | 返回 Err，回滚后实际状态被失败契约验证 | `build_behavior.rs::transaction_raise_enforces_error_ensures_after_rollback`、`failed_transaction_rolls_back_the_store` |
| F08 | begin/commit/rollback 后端故障 | 运行时 | rule + 阶段 + 后端错误；无误报成功、无错误丢失 | `build_behavior.rs::transaction_backend_failures_are_not_silent`（外层测试构建故障后端项目并**实际执行**其 3 个 cargo 测试） |
| F09 | 正常业务错误但状态保持正确 | 负向控制 | 不报错，返回 Err 且进程成功 | `build_behavior.rs::error_ensures_pass_when_state_preserved` |
| F10 | 合法成功实现 | 负向控制 | check 退出 0、build 成功、运行返回 Ok | `build_behavior.rs::valid_implementation_passes_check_build_and_contract_assertions`；编译期控制的合法实现见 `build_cmd.rs::build_generates_project_and_compiles` |

F08 的故障后端源码由外层测试生成到临时项目，但**执行断言针对生成项目的
`cargo test` 运行结果**，因此“生成了测试”与“测试已通过”不会被混淆。

### 2.4 当前不保证（能力空白清单）

以下事项**不在**当前承诺范围内，后续路线的进入条件见实施计划：

1. **任意分布式并发交错**：不证明跨请求/跨节点的并发正确性；乐观锁版本冲突只覆盖单后端已实现的冲突检测。
2. **活性**：不证明无死锁、无饥饿或最终必达。
3. **通用 SMT / 模型检查**：没有形式化求解器、TLA+ 导出或泛化模型检查。
4. **所有幂等冲突**：只覆盖已实现的幂等规则，不宣称穷举。
5. **commit 失败后的实际提交状态**：commit 失败时只报告明确故障与后端错误，真实提交结果**可能不确定**，不宣称已提交或已回滚。
6. **真实 PostgreSQL 连接验证**：未配置 `HENG_PG_URL` 时明确标记未执行，只有生成项目编译验证。
7. **生产级运行时**：生成的 HTTP 运行时仍是单全局锁分发，PostgreSQL 使用 NoTls，不适合直接对公网生产使用。
