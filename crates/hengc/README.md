# hengc

Heng（衡）语言的前端、静态检查器与 Rust 代码生成器。

Heng 是一门面向「人 + AI 共同编写」的通用语言：业务不变量、合法状态跃迁与副作用边界写成**编译器强制的契约**，而不是注释。人拥有 `intent` / `contract` / `effects`，AI 生成与迭代 `impl`，编译器当裁判。

- 前端：精炼类型、`schema` 实体、`enum`、`state` 状态机、`rule`（`intent` / `idempotency` / `context` / `contract` / `effects` / `impl`）、`transaction`，以及 `service` 块（把 rule 暴露成 HTTP 路由）。
- 静态检查：26 个诊断码（`E1xx`–`E6xx` / `W1xx`），覆盖非法跃迁、未声明副作用、契约不可验证 / 欠覆盖、路由与 rule 不一致等。
- 后端：生成零依赖的 Rust 项目，产出原生可执行文件；支持内存 / SQLite / PostgreSQL、乐观锁、事务回滚与 Outbox。
- AI 闭环：JSON 诊断、契约覆盖率、Spec-to-Test、按缺口补测、属性测试。

```bash
cargo install --path crates/hengc
hengc check examples/valid_reserve_stock.heng
```

文档见仓库：<https://github.com/gx1727/heng>

许可证：Apache-2.0
