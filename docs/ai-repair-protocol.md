# 最小 AI 修复闭环：实验协议与记录

本文档固定一个**可重复执行的 AI 修复实验协议**，并如实记录首批实验结果。
目标不是展示“AI 很强”，而是证明：Heng 的诊断能驱动修复，且机器能够拒绝
“通过削弱契约来修复”的答案。

## 1. 范围决策

- AI 由外部执行器提供。**`hengc` 不内嵌在线模型、API Key 或自动修改逻辑**；
  默认 CI 不访问任何在线服务。测试用仓库内固定的修复答案扮演外部 AI 输出。
- 实验只开放 `impl` 修改；`intent`、`contract`、`effects`、状态机、类型和
  service 声明保持不变。
- 实验输入、允许修改范围、检查命令与结果判定全部固定在
  `crates/hengc/tests/repair_protocol.rs`。

## 2. 每轮协议

```text
check --format json            # 记录诊断（实现语义错误：静态检查通过）
build + 运行                    # 记录初始失败信号（运行时契约捕获）
应用 AI 修复（仅 impl）
契约防篡改验收                  # AST 指纹比较，见 §3
check --format json            # 修复后诊断必须为 0 错误
build → spec test → 运行        # 契约测试与运行验证全部通过
保存记录                        # target/repair-reports/<实验名>.json
```

报告包含每轮诊断 JSON、初始失败信号、修改摘要、最终结果与判定
（修复成功 / 未修复 / 引入新错误 / 试图削弱契约）。

## 3. 契约防篡改验收

不靠提示词约束。验收器解析修改前后的源码，计算**契约指纹**：
类型、枚举、schema、状态机、service、import，以及每个 rule/function 的
参数、返回类型、intent、contract、effects、idempotency、context 等全部声明，
唯独排除 `impl_body`；行号被规范化。

- 指纹一致才允许进入后续验证：任何 contract/effects/state 变更都判实验失败。
- 仅 `impl` 的修改（包括 `on_abort` 体）指纹不变，不会被误伤。

## 4. 首批实验记录（三个完整“错误 → 诊断 → 修复 → 验证”）

| 实验 | 实现错误（仅 impl） | 初始失败信号 | 修复 | 验证结果 |
|---|---|---|---|---|
| f05-success-write | 成功路径把 `qty` 写成 999，契约要求 after 为 1 | `ensures violated: result.is_ok() implies sku_after.qty == 1` | 写值改为 1 | check 0 错误、build、spec test、运行均通过，输出 `Ok(0)` |
| f06-early-err | 提前 `return Err` 前把 `qty` 写成 999，破坏状态保持 | `ensures violated`（`ensures(err)` 阶段） | 写值改为保持前状态的 1 | 全部通过，合法业务错误 `Err(Boom)` 不被误伤 |
| f07-abort-tamper | `on_abort` 中把 `qty` 篡改为 42 | `ensures(err)` 失败，上下文含 `after=Some(SkuRow { qty: 42, .. })` | 删除 `on_abort` 中的篡改 | 全部通过；回滚后实际状态恢复 `qty = 1` 被失败契约确认 |

三个实验均为**修复成功**，且修改前后契约指纹一致。机器可读记录见
`target/repair-reports/`（每次运行协议测试自动重写，不入库）。

负向验收（`acceptance_rejects_contract_weakening`）：

- 删除 `ensures` → 指纹改变，拒绝；
- 放宽 `effects`（删除 write 声明）→ 指纹改变，拒绝；
- 修改状态机 `transitions` → 指纹改变，拒绝；
- 仅 `impl` 的合法修复（含仅 `on_abort` 变化）→ 指纹一致，不误伤。

## 5. 结论与剩余歧义（如实记录）

- **诊断可修复性**：`ensures violated` 携带 rule、契约阶段与实际状态快照，
  足以把失败定位到具体 impl 行为；三个实验的错误版本静态检查均通过，
  说明这类实现语义错误正是运行时契约的覆盖对象。
- **剩余歧义**：契约不总是直接给出“正确写值”，修复方需要从
  `*_before` 快照、参数与业务语义推断；当前协议不评估在线模型的推断成功率，
  在线实验结果只应进入独立实验报告，不成为构建依赖。
- **过程中发现并修复的夹具缺陷**：spec 生成的契约测试此前播种后不 commit，
  Memory 后端的 undo 日志未清空，rule 事务回滚会把未提交的种子一并撤销，
  导致失败契约读到不存在的 after 行。现已在播种语句后统一生成 commit
  （与 demo 的 seed 行为一致），由 f07 实验的 spec test 锁定。

## 6. 复现

```bash
cargo test -p hengc --test repair_protocol           # 三个修复实验 + 负向验收
cargo test -p hengc --test repair_protocol -- --nocapture
ls target/repair-reports/                            # 机器可读修复记录
```
