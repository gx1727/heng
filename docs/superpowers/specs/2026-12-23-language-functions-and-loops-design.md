# 设计：A 阶段第一刀 —— `function` 声明 + 循环 + 局部可变绑定

日期：2026-12-23
状态：待批准
关联：`docs/design/overview.md` §3.9 D9（函数、错误与模块）、`docs/design/spec-v0.1.md`

---

## 1. 意图与为什么

B 阶段把 Heng 产出的程序变成了能应答 HTTP 的业务服务（`service` 块 + `heng.toml` + 零依赖 HTTP 运行时）。但一写稍微真实一点的业务，就会撞到语言本身的墙：

1. **不能把长逻辑拆成可复用、可单测的小块**。今天所有代码只能写在 `rule.impl` 里；两条 rule 想共用同一段计算，只能复制粘贴。设计总纲 D9 早就定了「`function` 是纯计算单元、可被 rule 调用、且不得有 I/O」——但还没实现。
2. **不能写循环**。没有 `while` / `for`，也没有 `break` / `continue`，批量计算、重试、逐项校验全都写不了。
3. **变量不能重新赋值**。没有 `x = expr;` 语句，`let` 生成的也是不可变绑定——即使有了循环也没法累计结果。

这三件事凑在一起，是「能写真实业务」的最小充分条件。所以 A 阶段第一刀选它们，而不是 `import` / 泛型 / trait（它们的收益依赖先有 function 才有东西可复用）。

---

## 2. 目标 / 非目标 / 反目标

### 目标

1. **`function` 顶层声明**：纯计算单元，可被 rule 的 `impl` 与其它 function 调用；可声明 `contract { requires / ensures }`；不得有副作用、不得调用 rule。
2. **循环**：`while (cond) { ... }`、`for x in a..b { ... }`（整型区间）与 `for x in list { ... }`（`List<T>` 值），以及 `break;` / `continue;`。
3. **局部可变绑定与赋值**：`let` 生成的绑定可变（复用现有 `#![allow(unused_mut)]`），新增赋值语句 `x = expr;`。
4. **静态护栏**：function 的纯度在编译期强制（新增 `E701`–`E703` 诊断码），`hengc check` 与 `hengc build` 都拦得住。

### 非目标（本阶段不做）

- `import` / `pub` / 模块嵌套（下一刀）。
- 用户自定义泛型、trait、闭包、`async`、`mutable` 区域（v0.2 议题）。
- 列表字面量（`[1,2,3]`）——`for x in list` 语法可用，但今天只能从已有值（参数、`Option` 等）取 List，暂不新增构造语法。
- 规则互相调用（rule → rule）。仍保持「rule 只调 function」这一条清晰边界。
- 未知调用名的检查（调用了不存在的名字）：先不新设诊断码，交给 Rust 编译器报错（后续再补）。

### 反目标（出现即算失败）

- function 里能触发副作用却无人拦截（`db.*` / `outbox.enqueue` / `transaction`）。
- function 能调用 rule（把副作用藏进"纯"函数）。
- 为了循环就引入全局可变状态或破坏 `impl @ai` 的现有生成语义（契约断言顺序、事务、错误传播都不能变）。

---

## 3. 方案比较（选型记录）

### 方案 1（选中）：`function` 作为与 `rule` 并列的顶层声明，复用 rule 的块结构

```heng
function ApplyDiscount(
  qty: Quantity,
  unit_price: Money,
  tier: Tier
): Result<Money, DiscountError> {
  intent { "按数量档位计算折后金额。" }

  contract {
    requires(qty >= 1);
    ensures(result.is_ok() implies result_ok_amount >= 0);
  }

  impl {
    let mut total = unit_price * qty;
    if (tier == Tier.Wholesale) {
      total = total - total / 10;
    }
    return Ok(total);
  }
}
```

- **好处**：`contract` / `impl` 块、参数解析、表达式解析、错误传播（`or raise` / `or { ... }`）全部复用现有前端与 codegen 路径；HIR 里 function 与 rule 并列但语义不同，`service` / `effects` / `coverage` / `view` 都能一眼区分；纯度检查有明确的落点。
- **代价**：新增一个顶层关键字与一组 AST/HIR 节点、一组静态检查、一段 codegen；`spec_sync` 会要求同步把新码写进规范表。

### 方案 2：给 `rule` 加 `pure` 修饰符（`pure rule X(...)`）

- **好处**：改动最小——`parse_rule_decl` 里认一个修饰符即可。
- **代价**：把「带业务状态变更的单元」和「纯计算单元」混成一个概念：`view` / `coverage` / `impact` / `spec test` 全都要特殊分支；service 里路由到纯函数要额外拒绝；长期会污染双视图的语义。**不选。**

### 方案 3：只做 `impl` 内的局部 `function`（嵌套 fn）

- **好处**：只为了「拆长 impl」，不动顶层声明空间。
- **代价**：跨 rule 复用做不到（两条 rule 想共用同一段计算只能复制）；命名空间与作用域规则反而更复杂（嵌套作用域、遮蔽）。**不选。**

**选型结论**：方案 1。循环与赋值作为**语句层**扩展（不改表达式优先级、不引新表达式族，除 `a..b` 区间外）。

---

## 4. 设计

### 4.1 `function` 声明语法

```
function <Name>(<param>: <Type>, ...) [: <ReturnType>] {
  intent { "一句话说明" }          // 可选
  contract {
    requires(<expr>);              // 入口断言
    ensures(<expr>);               // 正常返回前的断言（可用 result）
  }                                // 可选
  impl {
    ...语句...
  }
}
```

语义约定：

- **纯度**：`impl` 内不得出现 `db.*` 调用、`outbox.enqueue`、`transaction` 块（`E701`）。
- **不得调用 rule**（`E702`）；**不得声明 `effects` / `context` / `idempotency` 块**（`E703`，写了就报）。
- **可被调用**：rule 的 `impl` 与其它 function 的 `impl` 都可以调用 function（`ApplyDiscount(qty, price)`）。
- **契约**：`requires` 在入口断言（与 rule 同机制）；`ensures` 在正常返回路径断言，可用 `result`（与 rule 同一套 `__result` 机制；早退的 `return` 路径不检查，与 rule 现状一致）。断言失败带上下文：`function=<名字> phase=requires|ensures`。
- **返回类型**：`Option<T>` / `Result<T, E>` / 标量 / 枚举 / `List<T>` 等既有类型；Rust 侧生成 `fn snake_name(args...) -> Ret`。
- **调用名映射**：Heng 里写 `ApplyDiscount(...)`，生成的 Rust 是 `apply_discount(...)`（与 rule 的 `snake` 命名一致）。

### 4.2 循环与赋值

```
while (cond) { ... }                 // 条件同 if 的写法
for i in 0..n { ... }                // 整型区间，i 的类型由 Rust 推断
for item in items { ... }            // List<T> 值
break;
continue;
x = expr;                            // 赋值语句
```

- `let` 生成的 Rust 绑定一律改为 `let mut`（生成项目已有 `#![allow(unused_mut)]`，不会引入警告）。
- `a..b` 是唯一的表达式层新增：`Expr::Range { start, end }`，生成 Rust `(a..b)`。
- 循环体可以包含 `let` / `if` / `match` / `return` / `raise` / 嵌套循环；`break` / `continue` 只能在循环体内出现（静态检查 → `E704`）。
- `transaction` 块内出现 `break` / `continue` 不新设规则；但 `raise` 与 `return` 的既有事务规则（`E301`）不变。

### 4.3 静态检查（新增 E7xx 段）

| 码 | 级别 | 触发条件 | 纠正方向 |
|---|---|---|---|
| `E701_IMPURE_FUNCTION` | ERROR | function 的 `impl` 里出现 `db.*` 调用 / `outbox.enqueue` / `transaction` 块 | 把副作用移到 rule；function 只做纯计算 |
| `E702_FUNCTION_CALLS_RULE` | ERROR | function 里调用了某条 rule | 反向依赖：让 rule 调 function，或被调逻辑提成 function |
| `E703_FUNCTION_HAS_EFFECTS` | ERROR | function 声明了 `effects` / `context` / `idempotency` 块 | 删掉这些块（它们只属于 rule） |
| `E704_LOOP_CONTROL_OUTSIDE_LOOP` | ERROR | `break` / `continue` 出现在循环体之外 | 移到循环体内或删掉 |

同步：`docs/design/spec-v0.1.md` 诊断表补这 4 行（`tests/spec_sync.rs` 锁定规范表 == 代码码表）。

### 4.4 生成与构建

- `generate_function(hir, f)`：生成 `fn snake_name(...)` + `requires` 断言 + `impl` 块 + `ensures` 断言 + `__result`（与 `generate_rule` 的骨架同构，但没有 ctx、没有快照、没有事务）。
- 调用点：`gen_expr` 的 `Expr::Call` 分支里，若 callee 是已声明的 function 名 → 生成 `snake_name(args)`。
- `hengc build`：生成前跑 `E701`–`E704` 的检查，有 error 就打印诊断并退出码 1（与 B 阶段 service 检查同一处理方式）；无 error 才生成。
- `hengc spec test` / `coverage` / `view` / `impact`：function 不参与（没有 effects 与契约覆盖率概念）；`view` 的架构视图暂不列 function（记为限制）。

### 4.5 验收（测试）

1. **静态检查单测**（`tests/function_check.rs`）：E701（db 调用 / outbox / transaction 各一）、E702、E703、E704 各一条；干净 function 零诊断；function 被 rule 调用零诊断。
2. **codegen 单测**（`codegen.rs` 内 `#[cfg(test)]`）：function 生成 `fn`、`requires` 断言、`ensures` 断言；`while` / `for` / `break` / `continue` / 赋值语句的生成；function 调用映射为 `snake_case`。
3. **端到端**（`tests/function_e2e.rs`）：项目里写一个 `function ComputeTotal` + 一条 rule 调用它（内含 `while` 循环与赋值累加），`hengc build` 成功并跑生成的程序/测试断言结果正确。
4. **回归**：`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace` 全绿；`demo/run.sh` 跑通。

### 4.6 文档

- `docs/guide.md`：语言速查补 `function` / `while` / `for` / 赋值；诊断码表补 E701–E704；限制节更新（去掉"没有循环"、保留"没有闭包/import/泛型"）。
- `README.md` / `README.en.md`：当前能力补 function 与循环；路线图加 M6（语言能力）行。
- `CHANGELOG.md`：新增 Unreleased 小节。

---

## 5. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| `let mut` 改造触碰既有 codegen 断言 | 现有生成测试变红 | 先改生成测试的期望值再改生成器（TDD），跑全量套件验证 |
| `for` 的类型无法静态校验（无类型推断） | 迭代不可迭代的值 → 生成 Rust 编译失败 | 设计上把 `for` 限定为「整型区间」与「List<T> 值」两种形态；其它形态由 Rust 编译器报错，文档写明 |
| 循环内 `return` / `raise` 与既有事务规则冲突 | 事务语义被破坏 | 复用 `E301` 的既有检查路径；事务内仍不允许 `return`（`E301`），`break`/`continue` 只在循环体 |
| function 的 `ensures` 引用 `result` 与 rule 写法混淆 | 用户写错 | 文档写明：`ensures` 里 `result` 就是返回值；不提供 `_before/_after` 快照 |
| 新增诊断码与 `spec_sync` 冲突 | 测试必红 | 与 B 阶段同样处理：同一次提交里同步规范表 |

---

## 6. 规格正确性检查（自查）

**由我拍定（工程判断，可推翻）**：

- 语法选 `function ... { contract impl }`（与 rule 同构），不选 `fn ... = expr` 的表达式体。
- 循环语法只用 `while (cond) { }` 与 `for x in a..b { }`；`a..b` 作为唯一新增表达式。
- `let` 一律生成 `let mut`（不新增 `mut` 关键字）。
- E701–E704 码段与措辞。
- 未知调用名（调用不存在的 function）暂不新设诊断码，交给 Rust 编译器。

**留给下一刀（明确记为后续）**：`import` / `pub` / 模块、泛型与 trait、闭包、`async`、列表字面量、未知调用名检查。

**需要你拍板的只有一件**（若不回复，默认按上面执行）：是否接受「`for` 只覆盖整型区间与 `List<T>` 值，不做类型推断」这个限制。我倾向于接受——类型推断是另一个层面的工程，先让循环可用。

---

## 7. 实施结果（2026-12-23）

A 阶段第一刀已落地，6 个任务全部完成（计划：`docs/superpowers/plans/2026-12-23-language-functions-and-loops.md`）。

**交付**：

- `function` 顶层声明（AST → parser → HIR）：复用 `rule` 的声明体解析（`parse_rule_like`）；`intent` / `contract { requires / ensures }` / `impl`；生成的 Rust 是 `pub fn snake(name) -> Ret`，调用点 `ApplyDiscount(...)` 映射成 `apply_discount(...)`。
- 语句层：`while (cond) { … }`、`for i in a..b { … }`、`for x in list { … }`、`break;`、`continue;`、`x = e;`；表达式层新增 `Expr::Range`；词法新增 `..` token 并修了数字字面量吞掉 `.` 的问题。
- `let` 生成的 Rust 绑定一律 `let mut`；Heng 源码里 `mut` 可写可不写（解析后忽略）。
- 静态检查 `E701`–`E704`：`checks/function.rs`（单文件 AST 的纯度/循环控制检查 + 合并 HIR 的 E702 检查）；`hengc check` 与 `hengc build` 闸门都会报。
- 文档：`spec-v0.1.md` 诊断表补 4 行（+ 4 行 E601–E610/W110 补齐到 guide）；`guide.md` 新增「3.7 function」与「循环与赋值」；`README.md` / `README.en.md` / `CHANGELOG.md` 同步。

**与设计的偏差**（均记录在执行台账）：

1. `contract.checks` 也算 `E703`（设计只写了 effects / context / idempotency 三个块）——function 没有状态快照，checks 无意义。
2. `ensure` 指导的 `result` 会被替换成生成的 `__result`（按完整标识符边界，不误伤 `result_ok` 这类名字）—— 让 `ensures(result >= 0)` 可用。
3. `let mut x = …` 在 Heng 里可写（`mut` 被接受并忽略）。
4. `collect_db_calls` / `collect_outbox_calls` 扩展为同时扫描 `let` / 赋值的 init 值（此前 `let x = db.Sku.get(..)` 会漏报 E201）。
5. 区间生成不带括号（`0..3`）。

**已知限制**（写进 CHANGELOG 与手册）：`for` 只覆盖整型区间与 `List<T>` 值、无类型推断；function 的 `ensures` 只覆盖正常返回路径（早退的 `return` 不检查，与 rule 一致）；function 不参与 coverage / spec test / view。
