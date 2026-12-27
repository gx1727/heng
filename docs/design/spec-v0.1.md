# Heng v0.1 语言规范草案

### 1. 语言定位与设计原则

**Heng（衡）** 是一门面向**人 + AI 协同开发**的**强类型业务规则语言**，主攻状态流转、业务边界校验、账务/库存等高可靠性业务逻辑。语法采用清爽显式的 `() {}` 块结构与分号结尾，避免缩进敏感带来的编辑和生成歧义。

核心设计原则：

- **规则决定能做什么，实现决定怎么做到：** AI 可以生成和迭代 `impl` 实现块，但不能擅自放宽 `contract` 或突破 `effects` 声明边界。
    
- **显式优于隐式：** 类型、状态跃迁、上下文来源、副作用与事务回滚均需显式声明，减少 AI 猜心思和绕过护栏的空间。
    
- **契约与验证分层兜底：** 类型系统、静态检查、契约/边界测试、事务与数据库约束协同工作，拒绝“契约只是注释或装饰”。
    

### 2. 核心概念与构造单元

|**构造 / 概念**|**职责定位**|**核心特征**|
|---|---|---|
|`**type**`|领域强类型与精炼约束|区分不同业务 ID（如 `Id<Order>`、`Id<User>`）、带币种/精度/范围的数值类型（如 `Money<CNY>`、`StockQty`），杜绝同类误传与非法值|
|`**state**`|状态机与合法跃迁定义|枚举合法状态并声明允许跃迁；默认拒绝未声明跃迁，支持 `deny` 优先于 `allow`|
|`**function**`|纯计算或无状态辅助计算|聚焦输入到输出的确定性计算，不承载业务状态跃迁与外部副作用|
|`**rule**`|业务状态变更与规则单元|串联 `intent`、`idempotency`、`context`、`contract`、`effects` 与 `impl`，是业务级核心单元|
|`**transaction**`|原子执行与回滚块|将多步状态变更、条件写库与 Outbox 事件入队纳入同一原子边界，失败走 `raise` + `on_abort` 回滚|

### 3. `() {}` 语法结构与关键规则

#### 3.1 完整语法示例（库存预占 `ReserveStock`）

```
type SkuId    = Id<Sku>;
type OrderId  = Id<Order>;
type Quantity = Int(min: 1);
type StockQty = Int(min: 0);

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
    on_mismatch: Err(ReserveError.IdempotencyConflict);
    replay: return_previous_result;
  }

  context {
    sku_before: Option<Sku> = db.Sku.get(sku_id);
    res_before: Option<StockReservation> = db.StockReservation.get(order_id, sku_id);
  }

  contract {
    requires(qty >= 1);

    checks {
      sku_before.is_some();
      sku_before.unwrap().available_qty >= qty;
      res_before.is_none() || res_before.unwrap().status == ReservationStatus.Pending;
    }

    ensures(result.is_ok() implies
      sku_after.available_qty == sku_before.unwrap().available_qty - qty);
    ensures(result.is_ok() implies
      res_after.status == ReservationStatus.Reserved);

    ensures(result.is_err() implies
      sku_after.available_qty == sku_before.unwrap().available_qty);
    ensures(result.is_err() implies
      res_after.status == res_before.map(|r| r.status));
  }

  effects {
    read(db.Sku, by: sku_id);
    read(db.StockReservation, by: (order_id, sku_id));
    write(db.Sku, by: sku_id, max_rows: 1, versioned);
    write(db.StockReservation, by: (order_id, sku_id), max_rows: 1, versioned);
    emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
  }

  impl @ai {
    let sku = match (sku_before) {
      Some(s) => s,
      None    => return Err(ReserveError.SkuNotFound),
    };

    if (sku.available_qty < qty) {
      return Err(ReserveError.InsufficientStock);
    }

    let next_qty: StockQty = sku.available_qty.checked_sub(qty) or {
      return Err(ReserveError.InsufficientStock);
    };

    transaction {
      let res = match (res_before) {
        Some(r) => {
          if (r.status != ReservationStatus.Pending) {
            raise ReserveError.InvalidState;
          }
          r
        },
        None => db.StockReservation.insert(
          order_id: order_id,
          sku_id: sku_id,
          qty: qty,
          status: ReservationStatus.Pending
        ) or raise ReserveError.Conflict,
      };

      db.Sku.set_available(
        id: sku_id,
        available_qty: next_qty,
        expected_version: sku.version
      ) or raise ReserveError.Conflict;

      transition(
        res.status,
        ReservationStatus.Reserved,
        expected_version: res.version
      ) or raise ReserveError.Conflict;

      outbox.enqueue(event.StockReserved(order_id, sku_id, qty))
        or raise ReserveError.OutboxFailed;
    } on_abort(err) {
      return Err(err);
    }

    return Ok(ReservationStatus.Reserved);
  }
}
```

#### 3.2 关键语义约定

- `**context**` **只读与显式快照：** 上下文读取默认只读，不产生写副作用；使用 `Option<T>` 表达可能不存在的实体，并用 `*_before` 快照避免 `old()` 语义歧义。
    
- **契约三段式（**`**requires**` **/** `**checks**` **/** `**ensures**`**）：** `requires` 表达调用前提，`checks` 表达业务状态/库存条件，`ensures` 明确成功与失败两种结果下状态与数据必须守住的不变量。
    
- **受控跃迁与并发守卫：** 状态变更必须经由 `transition(..., expected_version: ...)`，禁止直接给状态字段赋值导致绕过状态机或发生并发覆盖。
    
- **事务与 Outbox 一致性：** `transaction { ... }` 内业务失败使用 `raise` 触发回滚并由 `on_abort` 统一返回错误，禁止直接 `return` 导致“改一半却返回错误”的不一致。`begin` / `commit` / `rollback` 的后端结果不得忽略：`begin` 失败时不执行事务体或 `commit`；`rollback` 失败时立即失败并同时保留原业务错误与后端错误；`commit` 失败时立即失败并保留 rule、阶段与后端错误，但不宣称事务已提交或已回滚，因为真实提交状态可能不确定。

- **`*_after` 快照来源：** 成功分支的 `ensures` 里，`*_after` 由编译器从 `effects` 声明的写操作**参数合成**——写操作的最终参数即该字段的 after 值（例如 `db.Sku.set_available(available_qty: next_qty)` ⇒ `sku_after.available_qty == next_qty`）。引用了没有写操作支撑的 after 值将报 `E405`；引用的字段无法由写调用参数合成时报 `E401`。
- **失败分支 `ensures` 的执行时机：** `result.is_err() implies X` 在 rule/function 的失败返回路径执行，覆盖提前 `return Err`、`raise` 与事务 `on_abort` 返回；此时 `*_after` 表示返回调用方之前的**实际持久化状态**（出口处重读），而不是写调用参数。失败分支必须关联 `*_before` 快照，否则报 `E401`；前状态不存在时视为空真；状态读取失败按后端故障语义立即失败。

- **精炼类型是值域保证：** 若参数类型为 `Int(min: 1)`，则被调方可假设该参数 `≥ 1`，调用方有义务传入满足该区间的值。据此，`requires` 中被类型区间**完全蕴含**的前提是冗余的（`W104`），与类型区间**矛盾**的前提永不成立（`E404`），其余前提需在入口做运行时断言。

- **类型与 requires 的分工：** 精炼类型表达**全域不变量**（任何该类型的值都满足）；`requires` 表达**本次调用的额外前提**（在入口做运行时断言）。二者共存不矛盾。静态无法判定的前提由运行时断言兜底，并由 Spec-to-Test 生成用例覆盖。

- **检查时机分层：** 静态可判定的是单值精炼类型（常量字面量）、`effects` 白名单、状态跃迁合法性、事务结构与幂等结构；依赖运行时数据的跨对象不变量（`checks`、含 `*_before`/`*_after` 比较的 `ensures`）在运行期断言，并由 Spec-to-Test 生成用例覆盖。
    

### 4. 校验规则与诊断体系（v0.1）

|**诊断编号**|**级别**|**触发条件**|**纠正方向**|
|---|---|---|---|
|`**E101_INVALID_TRANSITION**`|`ERROR`|`transition` 的目标状态不在 `state.transitions` 合法跃迁集合内|修正目标状态或补充合法状态跃迁定义|
|`**W102_MISSING_CONCURRENCY_GUARD**`|`WARN`|`transition` 缺少 `expected_version` 或 `when` 并发守卫|补充版本/条件校验以防并发覆盖|
|`E201_UNDECLARED_EFFECT`|`ERROR`|`impl` / `transaction` 调用了 `effects` 白名单外的读/写操作或 Outbox 事件|在 `effects` 中显式声明对应读/写/事件能力|
|`**E202_EFFECT_SCOPE_EXCEEDED**`|`ERROR`|出现 `all` / `many` 等可能超出单行写范围的操作|收敛为精确主键与单行/受控范围操作|
|`W103_MISSING_ENSURES`|`WARN`|rule 声明了 `write` 效果但 `contract` 缺少 `ensures`|补写写后不变量，让契约覆盖数据变更|
|`W104_REQUIRES_REDUNDANT`|`WARN`|`requires` 前提已被参数类型的取值范围完全蕴含，是冗余前提|删除冗余前提，或改用更强的精炼类型约束|
|`E401_CONTRACT_UNVERIFIABLE`|`ERROR`|`ensures` 引用的 `*_after.field` 无法由写调用参数合成，或失败路径未保持 `*_before` 快照|对齐写操作参数与 after 引用；在失败分支保留 `*_before` 约束|
|`E402_CONTEXT_SIDE_EFFECT`|`ERROR`|`context` 中出现写/初始化类操作|上下文只做只读快照，副作用移到 `impl` 的 `transaction` 内|
|`E403_IDEMPOTENCY_ORDER`|`ERROR`|`idempotency` 声明晚于 `context`、缺少 `key`、`key` 字段不在函数签名中，或 `replay` 策略非法|把 `idempotency` 提前声明，补齐签名内 key 字段与 `replay: return_previous_result`|
|`E404_REQUIRES_UNSATISFIABLE`|`ERROR`|`requires` 前提与参数类型的取值范围矛盾，该前提永不成立|修正前提或放宽类型约束|
|`E405_AFTER_SNAPSHOT_MISSING`|`ERROR`|`ensures` 引用的 `*_after` 没有对应的写操作，after 值无从合成|在 `impl` 中补上对应写操作，或删除该 `ensures`|
|`E501_TYPE_MISMATCH`|`ERROR`|类型别名指向未知类型|修正别名目标或补齐类型声明|
|`E502_REFINEMENT_VIOLATION`|`ERROR`|字面量默认值违反精炼类型约束|修正字面量或放宽 refinement 约束|
|`E503_UNDECLARED_NAME`|`ERROR`|引用了未声明的类型、schema 实体或 `Id<T>` 的实体|补齐 `type` / `schema` 声明|
|`**E301_UNSAFE_TRANSACTION_EXIT**`|`ERROR`|`transaction` 块内直接 `return`，或缺少 `on_abort` 回滚出口|改用 `raise` 触发事务回滚并补齐 `on_abort`|
|`**E601_PROJECT_INVALID**`|`ERROR`|`heng.toml` 工程清单有未知配置项 / 配置段、缺少必填项，或源文件不存在|按工程清单格式修正 `heng.toml`|
|`**E602_INVALID_ROUTE**`|`ERROR`|路由的 HTTP 方法不在 GET / POST / PUT / PATCH / DELETE 内，或路径模板不合法|改正方法名与路径模板|
|`**E603_PARAM_BINDING_INVALID**`|`ERROR`|rule 参数没有绑定来源、被绑定到多个来源、绑定了不存在的参数，或绑定类型与 rule 声明不一致|补齐 / 修正 `path` `query` `body` 绑定声明|
|`**E604_UNKNOWN_RULE**`|`ERROR`|路由引用了不存在的 rule|改正 rule 名或补齐该 rule|
|`**E605_DUPLICATE_ROUTE**`|`ERROR`|同一 service 内出现重复的「方法 + 路径」|删掉重复路由或改路径|
|`**E606_RULE_ROUTED_TWICE**`|`ERROR`|同一条 rule 被多条路由引用|合并为一条路由，或拆成两条 rule|
|`**E607_ERROR_VARIANT_UNMAPPED**`|`ERROR`|rule 的错误枚举有变体没有状态码映射，或映射指向了不存在的变体|补齐 `error <变体> -> <状态码>;`|
|`**E608_INVALID_STATUS**`|`ERROR`|错误映射的状态码不在 200 / 201 / 204 / 4xx / 5xx 内|改成合法状态码|
|`**E609_ERROR_MAPPING_ON_NON_RESULT**`|`ERROR`|rule 不是 `Result` 返回，却声明了错误状态码映射|删掉错误映射，或让 rule 返回 `Result`|
|`**E610_PARAM_TYPE_NOT_BINDABLE**`|`ERROR`|rule 参数类型无法从 HTTP 输入绑定（仅支持标量 / `Id<T>` / 枚举 / `Option<上述>`）|换用可绑定的类型，或自行在 `impl` 里解析复杂入参|
|`**E701_IMPURE_FUNCTION**`|`ERROR`|`function` 的 `impl` 里出现 `db.*` 调用、`outbox.enqueue` 或 `transaction` 块|把副作用移到 rule；function 只做纯计算|
|`**E702_FUNCTION_CALLS_RULE**`|`ERROR`|`function` 体内调用了某条 rule|反向依赖：让 rule 调 function，或把逻辑提成 function|
|`**E703_FUNCTION_HAS_EFFECTS**`|`ERROR`|`function` 声明了 `effects` / `context` / `idempotency` 块，或写了 `contract.checks`|删掉这些块，改用 `requires` / `ensures`|
|`**E704_LOOP_CONTROL_OUTSIDE_LOOP**`|`ERROR`|`break` / `continue` 出现在循环体之外|移到 `while` / `for` 循环体内或删掉|
|`**E801_UNKNOWN_MODULE**`|`ERROR`|`import <模块>;` 找不到同名文件|改正模块名或把文件加入 `[sources].files`|
|`**E802_PRIVATE_ACCESS**`|`ERROR`|引用了别的模块里没有 `pub` 的声明|给声明加 `pub`，或把它留在本模块内|
|`**E803_MISSING_IMPORT**`|`ERROR`|引用了别的模块导出的名字却没有 `import` 那个模块|在文件顶部补 `import <模块>;`|
|`**E804_IMPORT_CONFLICT**`|`ERROR`|两个被导入的模块导出同名名字，或与本地声明同名|只导入一个，或改名|
|`**E805_DUPLICATE_MODULE**`|`ERROR`|两个文件 stem 相同，或同一模块被 import 两次|改名文件 / 删掉重复的 import|
|`**W120_UNUSED_IMPORT**`|`WARN`|导入了模块但没有用到它的任何导出名|删掉该 `import`|
|`**E806_UNKNOWN_QUALIFIER**`|`ERROR`|限定访问 `q.X` 的前缀 `q` 不是本文件 import 的模块名或别名|在顶部补 `import <模块> as q;` 或改正前缀|
|`**W110_SERVICE_ENTRY_IS_DEMO**`|`WARN`|工程里有 `service` 块，但入口模式是 `demo`，HTTP 服务不会启动|把 `heng.toml` 的 `entry` 改成 `auto` 或 `custom`|