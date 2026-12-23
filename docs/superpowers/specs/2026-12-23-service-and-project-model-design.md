# 设计：Heng 业务程序落地（B 阶段）——项目模型 + 声明式服务

日期：2026-12-23
状态：待批准
关联：`docs/design/spec-v0.1.md`（v0.1 语言规范）、`docs/design/overview.md`（设计总纲）、`docs/guide.md`（使用手册）

---

## 1. 意图与为什么

Heng v0.1 的编译器已经能产出**带契约保证**的原生二进制，但产出的入口是 `print_api() + run_demo()`：播种默认数据、用默认值跑一遍每条 rule、打印表内容。也就是说，**今天 `hengc build` 出来的东西不能当业务程序跑**，只能演示「源码 → 契约断言 → 事务 → 存储」链路。

这带来两个后果：

1. 对外的说服力缺失：任何想评价 Heng 的人（包括潜在用户和 AI Agent）拿到的都是一个 demo 二进制，看不到「一个真的业务系统长什么样」。
2. 语言能力的优先级无法被真实需求排序：`function` / 循环 / `import` 该先做什么，只能靠拍脑袋。

本阶段要做的：**让 Heng 程序具备「可声明的服务形态 + 工程形态」**，即

- 工程形态：`heng.toml` 项目清单，取代「命令行传一串 `.heng` 路径」；
- 服务形态：`.heng` 里声明 `service` 块，编译器生成 HTTP 路由，路由背后就是一条受契约约束的 rule。

选这条路的理由与本项目一脉相承：**能被机器强制的东西就不该只是注释**。路由 ↔ rule 的对应关系、参数 ↔ 类型（含精炼类型）的对应关系、状态码 ↔ 错误枚举的对应关系，全部变成**编译期可检查的**。如果走「用户手写 HTTP 胶水」的路子，胶水里就能绕过 `effects` 边界直接写库，Heng 唯一的差异化承诺（副作用被圈在声明里）就漏了。

---

## 2. 目标 / 非目标 / 反目标

### 目标

1. `heng.toml` 成为一等工程清单：`check` / `build` / `view` / `impact` / `coverage` / `spec test` / `lsp` 全部认它；老的「传多个 `.heng` 路径」保持可用。
2. `.heng` 支持 `service` 块，编译器生成：路由表、参数解析与类型校验、JSON 编解码、HTTP 服务。
3. `hengc build` 产出的程序**开箱即是一个能应答 HTTP 请求的业务服务**（默认内存后端，可切 SQLite/PostgreSQL）。
4. `service` 块的错误在**编译期**报出（新的 E6xx 诊断码），不留到运行期。
5. 一个真实 dogfood 示例：订单服务（`.heng`）+ 端到端 HTTP 测试（起服务 → 发请求 → 断言状态与响应）。
6. 发布准备：`cargo publish --dry-run` 通过、README/手册补齐新用法。

### 非目标（本阶段不做）

- 认证鉴权、TLS、CORS、多租户、限流、请求追踪。
- 异步 / 并发模型（服务层用「每连接一线程」的同步模型；`async` 留到 v0.2）。
- 用户自定义泛型、trait、`import`、循环——属于 A 阶段（语言能力），但 B 阶段的设计不能把门堵死。
- `service` 块里写任意业务逻辑：service 块只做**声明**（路由 + 参数 + 映射），业务逻辑仍在 `rule.impl` 里。
- 第二个后端（Go）。

### 反目标（出现即算失败）

- 为了「能跑服务」而引入**不受契约保护**的旁路：任何写库都必须仍走 rule。
- 生成的项目依赖一堆 crates，导致 `hengc build` 的编译时间不可接受。
- service 声明与实际生成的路由行为不一致（声明什么、跑起来必须是什么）。

---

## 3. 约束

1. **零依赖优先**：默认生成的项目目前只有 std。HTTP/JSON 是否引第三方依赖，是一个明确的取舍点（见 §4）。
2. **当前表达力有限**：Heng v0.1 没有 `function`、没有循环、没有闭包 → service 声明必须是**表驱动**的，靠编译器在 Rust 侧展开，不能要求用户写循环。
3. **诊断码体系**：现有 E101–E503 已占满 E1–E5 段；新诊断从 **E6xx** 起（服务与工程模型段）。
4. **Rust 1.98+**，edition 2021。
5. **CI 必须绿**：`cargo fmt --check` / `cargo clippy -- -D warnings` / `cargo test --workspace`。

---

## 4. 方案比较（选型记录）

### 方案 1：声明式 `service` 块 + 自研零依赖 HTTP/JSON 运行时 ✅ 选中

`.heng` 里写：

```heng
service Orders {
  route POST /orders            -> PlaceOrder;
  route GET  /orders/{order_id} -> GetOrder;
}
```

编译器生成路由表与 HTTP 服务骨架；HTTP 解析与 JSON 编解码手写（仅 std）。

- **好处**：路由 ↔ rule 的对应关系可静态检查；生成项目零依赖，`hengc build` 编译快；契约边界不被绕过。
- **代价**：HTTP/JSON 手写代码有 bug 风险（用 e2e 测试兜住）；功能面窄（只支持我们需要的那部分 HTTP）。

### 方案 2：声明式 `service` 块 + 引入 `axum` / `serde` 等依赖

- **好处**：HTTP 与 JSON 成熟稳健，代码量少。
- **代价**：生成项目变成多依赖工程（构建变慢、供应链面变大）；`serde` 派生与生成代码的契合要额外处理；与「生成物尽量小而可控」的项目气质不符。
- **备选**：若实现过程中发现手写 HTTP/JSON 的测试成本过高，**降级到方案 2 是一个明确的、可回退的开关**（`heng.toml` 里 `http.deps = "axum"`），不是推翻重来。

### 方案 3：只做逃生舱（`heng.toml` + 允许用户手写 `main.rs` 调 rule），不做 HTTP

- **好处**：最快，零新语言构造。
- **代价**：回到「胶水里能绕过契约」的老问题；演示不出业务系统。

**选型结论**：方案 1；并在实现中保留向方案 2 回退的可能（§7 的第 4 步设了检查点）。

---

## 5. 设计

### 5.1 工程模型：`heng.toml`

```toml
[project]
name = "orders"        # 生成 crate 名与服务名
db = "memory"          # memory | sqlite | postgres（build 时可覆盖）
entry = "auto"         # auto | demo | custom

[service]
host = "127.0.0.1"
port = 8080

[sources]
files = ["src/models.heng", "src/rules.heng"]   # 顺序有意义：类型先于使用
```

- `[sources].files` 顺序即声明顺序；跨文件解析：后一个文件可引用前面已声明的类型/状态/schema/rule。
- **不引入 `import` 语法**（那是 A 阶段）：现在的「同一批次文件共享一套声明空间」保持不变，只是把文件清单显式化。
- 所有子命令的输入统一为：`[--project <heng.toml>]` 或 `<文件>...`。两者都给出时 `--project` 优先；`--project` 与 `<文件>...` 互斥（报错）。
- `hengc new project --name X` 生成骨架：`heng.toml` + `src/main.heng` + `README`。（`hengc new rule` 保留；`new project` 是新增子命令。）
- `heng.toml` 解析失败 → 新诊断 **E601**（配置错误，带行号）。

### 5.2 `service` 块语法

```
service <ServiceName> {
  route <METHOD> <path> -> <RuleName> [as <ResponseName>];
  route <METHOD> <path> -> <RuleName> [as <ResponseName>] {
    // 可选：参数绑定说明
    path order_id: OrderId;
    body  payload: PlaceOrderRequest;
    query include: Bool;
  }
}
```

- `METHOD ∈ { GET, POST, PUT, PATCH, DELETE }`（其它 → E602）。
- `path` 形如 `/orders/{order_id}`，占位符名必须是合法的 rule 参数名。
- `route ... -> Rule` 表示：**该路由调用这条 rule**，rule 的参数由路径占位符 / 查询串 / JSON 体按名字提供。
- 参数绑定默认规则（可省略上面的绑定块，用默认推断）：
  - 路径占位符 `{x}` → rule 参数 `x`；
  - rule 参数若是**基本类型**且在路径里没出现 → 视为**查询参数**（可选，缺省用类型零值？**不**：缺省即报错，查询参数必填，除非显式标 `?`）；
  - 其余标量参数 → 必须出现在 JSON 体里（POST/PUT/PATCH）。
  - **一个 rule 参数只能绑定一次**（重复 → E603）。
- 响应：rule 返回 `Result<T, E>` → 成功 `200` + `T` 的 JSON；失败按错误枚举分支映射状态码（见下）。非 `Result` 返回 → 恒 `200`。
- `service` 块**不能**引用不存在的 rule（E604）、不能有重复的 `METHOD + path`（E605）、不能给一条 rule 声明两个路由（E606，除非显式允许？——本阶段**不允许**，一条 rule 至多一条路由）。
- service 块**只能**在文件顶层出现一次（一个 `.heng` 文件至多一个 service 块；一个项目至多一个 service 块——多 service 留到以后）。

### 5.3 状态码与错误映射

规则（确定性、可静态检查）：

- rule 返回 `Result<Ok, Err>` 且错误枚举**每个变体**都有显式映射 → 用该映射；
- 未显式映射的错误变体 → 默认 `409 Conflict`（业务冲突）？**不**：默认应为 `500`，因为未映射意味着「开发者没想过」。因此**每个错误变体必须显式映射**，否则编译期 **E607**（未映射的错误变体）。
- 显式映射写在 `service` 块里：

```
service Orders {
  route POST /orders -> PlaceOrder as OrderReceipt {
    error InsufficientStock -> 409;
    error NotFound -> 404;
  }
}
```

- `requires` 不满足 → `422`（契约前置条件不满足）；`checks` 失败 → `409`（业务前置不满足）；契约断言失败 → `500`（实现违约，**这是 bug**，日志里带 before/after 上下文）。
- **实现方式**：当前 codegen 把 `requires` / `checks` / `ensures` 编成 `runtime::assert_or_panic`（panic 而非 Result）。HTTP 层用 `std::panic::catch_unwind` 包裹 rule 调用，按 panic 消息前缀分类（`requires violated` → 422，`check violated` → 409，其余 → 500），并临时替换 panic hook 以免污染 stdout。这样**不必改动既有 codegen 与其断言语义**。若后续把契约违约改成显式错误类型（v0.2 议题），本节映射逻辑可平滑替换。
- 状态码只允许 4xx / 5xx / 200 / 201 / 204；其它 → E608。

### 5.4 生成的运行时：HTTP + JSON

新增生成物 `src/http.rs`（来自 `hengc::runtime_http::HTTP_SOURCE`，与现有 `runtime.rs` 同套路子：整段源码字符串常量）。

- **HTTP/1.1 服务器**：`std::net::TcpListener` + 每连接一线程；支持 `Content-Length` 与 `Connection: close`；不做 keep-alive（v0.2 再谈）。
- **路由匹配**：编译期生成的静态路由表 + 运行时线性匹配（路由数量是业务级，几十条以内，线性足够）；路径模板在编译期拆成「字面量段 / 参数段」。
- **JSON**：手写最小实现——`Value`（null/bool/int/float/string/array/object）、序列化器、**解析器**（严格子集：标准 JSON，对象/数组/字符串/数字/布尔/null；拒绝尾随垃圾）。请求体解析失败 → `400`。
- **值 → JSON 的映射**：Heng 类型 → JSON：`Int` → number、`Float` → number、`Text` → string、`Bool` → bool、`Id<T>` → **string**（域 ID 在对外契约里是标识符，跨系统更稳、不泄露存储实现；与 SQLite/PostgreSQL 内部的整型存储不同，转换发生在 HTTP 边界）、`Option<T>` → null 或 T、enum → 字符串变体名、`state` → 字符串变体名、schema 结构体 → object（字段名为 snake_case）、`List<T>` → array、`Map` → object。
- **错误响应体**：统一 JSON：`{"error": {"code": "InsufficientStock", "message": "...", "context": {...}}}`；契约断言失败时 `context` 含 before/after 快照（复用现有 `assert_or_panic` 的上下文拼装逻辑）。

### 5.5 生成项目的形态

```
<out>/
├── Cargo.toml            # 名字来自 heng.toml [project].name
├── src/
│   ├── lib.rs            # app / runtime / runtime_http /（可选 runtime_sqlite|runtime_pg）
│   ├── app.rs            # 类型、schema、rule、路由表、service 入口
│   ├── main.rs           # 由 [project].entry 决定：auto → 启动服务；demo → 现有 run_demo
│   ├── runtime.rs        # 现有运行时
│   └── runtime_http.rs   # 新增：HTTP + JSON + 路由分发
└── tests/                # spec test 生成物（现有）
```

- `entry = "auto"`（默认）：`main` 启动 HTTP 服务（读 `HENG_HOST` / `HENG_PORT` 环境变量，默认 `127.0.0.1:8080`）。
- `entry = "demo"`：保持现有 `run_demo()` 行为（向后兼容，demo 脚本继续用）。
- `entry = "custom"`：`hengc build` 生成 `src/main.rs` 为薄壳，并复制用户放在项目里的 `custom_main.rs`（用户手写 Rust；**逃生舱，明确标注：手写代码不受契约保护**）。这是方案 3 的能力作为逃生舱保留，不作为默认路径。
- 无 `service` 块时，`entry = "auto"` 等价于 `demo`（并给一条提示）。

### 5.6 诊断码（新增 E6xx 段）

| 码 | 含义 |
|---|---|
| E601 | `heng.toml` 解析/校验失败（缺字段、未知键、路径不存在） |
| E602 | 非法 HTTP 方法 / 非法路径模板 |
| E603 | 参数绑定冲突（同一 rule 参数绑定多次 / 绑定了不存在的参数） |
| E604 | `service` 引用了不存在的 rule |
| E605 | 重复的 `METHOD + path` 路由 |
| E606 | 一条 rule 被多条路由引用 |
| E607 | rule 的某个错误变体未映射状态码 |
| E608 | 非法状态码 |
| E609 | route 的 rule 不是 `Result` 返回，但使用了 `error ... ->` 映射 |
| E610 | rule 参数类型无法从 HTTP 输入绑定（只支持标量 / `Id<T>` / `enum` / `Option<上述>`；schema 结构体暂不支持） |
| W110 | 项目里存在 `service` 块但 `entry = "demo"`（提示：服务不会启动） |

E6xx 与 W110 的等级、措辞遵循现有诊断风格（`diagnostic.rs`），文案需可操作（带 suggestion）。

### 5.7 服务钩子（鉴权预留）

本阶段不实现鉴权，但**预留一个钩子点**，避免将来改生成代码结构：

- 在 `heng.toml` 的 `[service]` 段可写 `middleware = "src/hooks.rs"`（可选）。
- 若该文件存在，`hengc build` 把它复制进生成项目，并在每次请求进入 rule 之前调用：

```rust
// src/hooks.rs（用户手写，Rust 层面）
pub fn before_request(meta: &RequestMeta) -> Option<Response> { None }  // None = 放行
```

- 返回 `Some(response)` 则直接应答（用于 401/403 等），不再进入 rule。
- 该文件是**逃生舱**：手写 Rust 不受契约保护，文档中明确标注。
- 生成代码必须容错：`hooks.rs` 不存在时生成项目照常工作（不生成调用点）。

### 5.8 CLI 表面

```
hengc new project --name <名字> [--in <目录>]
hengc build [--project heng.toml] [--out <目录>] [--db memory|sqlite|postgres]
hengc check|contract|coverage|view|impact|spec test [--project heng.toml] [<文件>...]
hengc lsp [--project heng.toml]
```

- 不带 `--project` 且无文件 → 报错提示。
- 自动发现：当前目录存在 `heng.toml` 时默认使用（`hengc build` 在项目内直接跑即可）。

### 5.9 dogfood 示例与验收

新增 `demo/orders/`：
- `heng.toml` + `src/models.heng`（类型、状态、schema）+ `src/rules.heng`（`PlaceOrder` / `CancelOrder` / `GetOrder`）+ `src/service.heng`（`service` 块）。
- 端到端测试 `crates/hengc/tests/service_e2e.rs`：
  1. `hengc build --project demo/orders/heng.toml --out /tmp/...`；
  2. 起进程（内存后端，端口 0 → 实际端口由子进程打印）；
  3. `POST /orders` → 200 且返回 JSON 正确；
  4. 超卖 → 409 且错误码为 `InsufficientStock`；
  5. `GET /orders/{id}` → 200；不存在 → 404；
  6. 非法 JSON 体 → 400；
  7. 违反 `requires`（如 qty=0）→ 422；
  8. 非法状态跃迁（如取消已取消订单）→ 409。
- 契约层断言：编译期错误样例（E602–E609 各一条）在 `examples/` 或 tests 内固化为回归用例。

### 5.10 发布准备

- `cargo publish --dry-run` 通过（补 `readme`、`keywords`、`categories`、LICENSE 文件已就位）。
- `CHANGELOG.md`（首次，v0.1.0）。
- README 增补：`heng.toml` 项目、`service` 块、HTTP 用法；README.en.md 同步。
- **不**真正发布到 crates.io：用户已拍板本阶段只跑验证（`--dry-run`），真发另行拍板。

---

## 6. 实施顺序（本阶段内部）

1. `heng.toml` 解析与工程模型 + E601 + CLI 贯通（`check`/`build`/LSP 认项目）。
2. `service` 块：AST → parser → HIR → 新诊断 E602–E609/W110（此时还没有 HTTP）。
3. codegen：生成路由表 + `runtime_http.rs`（HTTP + JSON）+ `main.rs` 新形态。
4. **检查点**：若手写 HTTP/JSON 的实现量或测试成本失控 → 切方案 2（axum/serde），此时设计其余部分不变。
5. dogfood 示例 + e2e 测试 + demo 脚本更新。
6. 发布准备 + 文档（README/guide/README.en/CHANGELOG）。

---

## 7. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 手写 JSON 解析有洞 | 请求体解析错误行为不可预期 | 严格子集 + 专门的 JSON 单测（嵌套、转义、数字边界、拒绝尾随内容）+ e2e 覆盖 400 分支 |
| 路由参数与 rule 参数的默认绑定推断太隐晦 | 用户困惑 | 绑定规则写进 spec 与手册；E603/E604 给出 suggestion；`view --mode arch` 打印路由 ↔ rule 映射表 |
| service 块语义膨胀（想做鉴权/中间件） | 范围失控 | 本阶段 service 块只做声明；鉴权等留到 v0.2 讨论 |
| 生成项目编译时间上升 | 影响 AI 试错闭环 | 保持零依赖；不引 serde/axum（除非 §6 第 4 步检查点触发） |
| `heng.toml` 与多文件解析组合出边界 bug | 检查结果不一致 | 顺序即声明顺序；跨文件引用缺失时报 E603/E604 类诊断；加「同内容不同文件顺序」的一致性测试 |
| `catch_unwind` 捕获契约违约 panic | 掩盖真实 panic / 消息前缀被改动则映射失准 | 只在 HTTP 请求路径包裹；前缀分类表集中在 runtime_http 一处并写单测；非契约 panic 一律 500 且保留原始消息 |

---

## 8. 规格正确性检查（自查版）

**用户已拍板（2026-12-23）**：

- service 走声明式 `service` 块（方案①）。
- `Id<T>` 在 JSON 中序列化为 **string**。
- crates.io **只跑 `cargo publish --dry-run` 验证**，本阶段不真发。
- **预留服务钩子**（middleware 扩展点，见 §5.7），本阶段不实现鉴权。
- B 阶段结束后**立刻进入 A 阶段**（语言能力），不先观察一段时间。

**已被项目/对话回答**：零依赖优先；不引入 `import`（A 阶段范围）。

**由我拍定（工程判断，可推翻）**：E6xx 段号分配；每连接一线程的同步模型；`entry` 三态（auto/demo/custom）；service 块至多一条 rule 一条路由；默认入口自动读 `heng.toml`；契约违约用 `catch_unwind` + 消息前缀分类。

## 9. 阶段衔接

B 阶段完成后**立即进入 A 阶段**（语言能力：`function` / `import` / 循环 / trait / `mutable` 区域），按 `docs/design/overview.md` 的 v0.2 方向展开。B 的设计已经为 A 留门：`service` 块只做声明（不引入新的表达式能力）、跨文件引用走「同批文件共享声明空间」（A 阶段演进为 `import` 时，`heng.toml` 的 `[sources].files` 语义保持不变）。

---

## 9. 待用户拍板的开放项

1. **域 ID 的 JSON 表示**：`Id<Order>` 序列化成 number（与存储一致）还是 string（更防泄漏、跨系统更稳）？
2. **是否现在就发布 crates.io**：本阶段只做 `cargo publish --dry-run` 验证，还是允许真发 v0.1.0？
3. **服务是否需要鉴权占位**：本阶段完全不做鉴权（即便只是「预留 middleware 钩子」）可以吗？
4. **A 阶段（语言能力）在 B 之后立刻开始，还是先让 B 稳定一段时间**（例如先发一版、收集反馈）？

---

## 10. 实施结果（2026-12-23）

B 阶段已落地，8 个任务全部完成（计划：`docs/superpowers/plans/2026-12-23-service-and-project-model.md`）。

**交付**：

- `heng.toml` 工程模型（`project.rs`）：`[project]` / `[service]` / `[sources]`，手写迷你 TOML 解析器，零新增依赖；所有子命令支持 `--project`，并自动发现当前目录的 `heng.toml`；`hengc new project` 生成骨架。配置错误 → `E601`。
- `service` 块前端（AST → parser → HIR）与静态检查 `E602`–`E610` / `W110`，在 `hengc check` 的**合并 HIR** 通道上运行。
- 零依赖 HTTP/JSON 运行时 `runtime_http.rs`（自包含 std 模块，`include_str!` 复制进生成项目）。
- codegen 生成路由表 + per-route 处理器（参数绑定与类型转换、错误映射、契约违约的 panic 分类），`hengc build` 产出的程序默认启动 HTTP 服务。
- `entry` 三态：`auto`（有 service 就起服务）/ `demo`（演示入口）/ `custom`（用户 `custom_main.rs`）。
- middleware 钩子预留（`[service] middleware = "src/hooks.rs"`）。
- dogfood：`demo/orders/` 订单服务 + `crates/hengc/tests/service_e2e.rs`（12 个场景的真实 HTTP 断言）+ `demo/run.sh` 第 11 步。
- 发布准备：`CHANGELOG.md`、crate 级 README、`cargo publish --dry-run` 通过（**未真发**）。

**与设计的偏差**（均记录在执行台账）：

1. 参数绑定改为**显式**（取消隐式推断）：路径占位符是 `path` 绑定的语法糖；未绑定 → `E603`。
2. `Id<T>` 在 JSON 中序列化为 **string**（用户拍板）；请求侧同样接受 string。
3. 状态码集合收紧为 200 / 201 / 204 / 4xx / 5xx。
4. HTTP 边界额外校验**精炼类型取值域**，违反返回 422。
5. 运行时后端句柄由 `Rc<RefCell<dyn Backend>>` 改为 `Arc<Mutex<dyn Backend>>`（`Backend: Send`），使服务可按连接并发。

**已知限制**（写进 CHANGELOG 与手册）：失败路径的 `ensures` 暂不检查（失败路径早退，断言点不可达）；HTTP 服务无 TLS / 限流 / 追踪；一次一个 service 块；LSP 暂不报 service 诊断。
