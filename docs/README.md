# 文档索引

Heng（衡）的设计文档与开发过程记录都在这里。除特别说明外，文档语言为中文。

## 使用

| 文档 | 内容 |
|---|---|
| [使用手册](guide.md) | 安装、第一个程序、语言速查、命令参考、存储后端、AI 协同工作流、诊断码表、常见问题 |

## 设计与规范

| 文档 | 内容 |
|---|---|
| [设计总纲](design/overview.md) | 意图与动机、目标 / 非目标、关键设计决策（D1–D9）、风险与里程碑 |
| [v0.1 语言规范草案](design/spec-v0.1.md) | 语言定位、核心构造、语法示例、语义约定与诊断码表 |
| [命名与整体定位](design/positioning.md) | 名称来源、标语与核心构造速览 |
| [发展方向](design/direction.md) | 人机协同开发方式的变化与对语言设计的要求 |
| [设计方向](design/design-direction.md) | 五位一体的设计理念：意图 / 契约 / 实现分离、显式声明、验证前置、双视图、可替换演进 |

> 规范与实现的同步由 `crates/hengc/tests/spec_sync.rs` 检查；当前原型的状态与已实现能力以根目录 [README](../README.md) 为准。

## 原型与过程记录

| 文档 | 内容 |
|---|---|
| [Rust 校验器原型代码](prototype/rust-checker-prototype.md) | `hengc` 的代码来源与最初的原型设计 |
| [实现计划](plans/) | M0–M3 的实施计划（历史存档）。其中的路径、勾选状态与“待办”只反映当时的状态 |

- [M0–M1：前端与静态护栏](plans/m0-m1-frontend.md)
- [requires 静态检查](plans/requires-checking.md)
- [M2-1：表达式](plans/m2-1-expressions.md)
- [M2-2a-1：代码生成](plans/m2-2a-1-codegen.md)
- [M2-2a-2：rule 与运行时](plans/m2-2a-2-rules.md)
- [M2-2b：SQLite 持久化](plans/m2-2b-sqlite.md)
- [M3：AI 闭环](plans/m3-ai-loop.md)
