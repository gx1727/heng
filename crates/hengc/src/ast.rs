//! Heng 抽象语法树。
//!
//! v0.1 的契约表达式以文本形式保存在 `ContractDecl` 中。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default)]
pub struct ProgramAst {
    pub types: Vec<TypeDecl>,
    pub enums: Vec<EnumDecl>,
    pub schemas: Vec<SchemaDecl>,
    pub states: Vec<StateDecl>,
    pub rules: Vec<RuleDecl>,
    pub functions: Vec<FunctionDecl>,
    pub services: Vec<ServiceDecl>,
    /// `import <模块>;` 语句（按出现顺序）。
    pub imports: Vec<ImportDecl>,
}

/// 一条 `import <模块> [as <别名>];` 语句。
///
/// 没有 `as` 时是未限定导入（把对方的 `pub` 名字倒进当前命名空间，也允许 `models.X` 限定写法）；
/// 有 `as` 时是命名空间式导入（只能 `m.X`，不引入未限定名）。
#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub name: String,
    pub alias: Option<String>,
    pub line: usize,
}

/// 类型参数声明：`T` 或 `T: Numeric`。
#[derive(Debug, Clone)]
pub struct TypeParamDecl {
    pub name: String,
    pub constraint: Option<String>,
    pub line: usize,
}

/// `function` 声明：纯计算单元（无副作用、不得调用 rule）。
#[derive(Debug, Clone)]
pub struct FunctionDecl {
    pub name: String,
    /// 是否 `pub` 导出（默认私有，只能本模块用）。
    pub is_pub: bool,
    pub line: usize,
    pub params: Vec<Param>,
    pub return_type: Option<String>,
    pub intent: Option<String>,
    pub contract: Option<ContractDecl>,
    pub impl_body: Vec<crate::expr::Stmt>,
    /// 是否（非法地）声明了 `effects` / `context` / `idempotency` 块（E703 用）。
    pub has_effects: bool,
    pub has_context: bool,
    pub has_idempotency: bool,
    /// 类型参数列表：`function Max<T: Numeric>(...)`。
    pub type_params: Vec<TypeParamDecl>,
}

/// `service` 声明：把 rule 暴露成 HTTP 路由（只做声明，不写业务逻辑）。
#[derive(Debug, Clone)]
pub struct ServiceDecl {
    pub name: String,
    pub routes: Vec<RouteDecl>,
    pub line: usize,
}

/// 一条路由声明。
#[derive(Debug, Clone)]
pub struct RouteDecl {
    /// HTTP 方法（`GET` / `POST` / ...），语义校验在 `checks::service`。
    pub method: String,
    /// 路径模板，如 `/orders/{order_id}`。
    pub path: String,
    /// 背后的 rule 名。
    pub rule: String,
    /// `as <名字>`：仅用于文档与展示。
    pub response: Option<String>,
    /// 参数的显式绑定。
    pub bindings: Vec<ParamBindingDecl>,
    /// 错误变体 → HTTP 状态码。
    pub errors: Vec<ErrorMappingDecl>,
    pub line: usize,
}

/// 参数来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingSource {
    /// 路径占位符。
    Path,
    /// 查询串。
    Query,
    /// JSON 请求体字段。
    Body,
}

/// 参数绑定声明：`path order_id: OrderId;`。
#[derive(Debug, Clone)]
pub struct ParamBindingDecl {
    pub source: BindingSource,
    /// rule 的参数名。
    pub name: String,
    /// 声明的类型（必须与 rule 参数类型一致）。
    pub ty: String,
    pub line: usize,
}

/// 错误变体到状态码的映射：`error OutOfStock -> 409;`。
#[derive(Debug, Clone)]
pub struct ErrorMappingDecl {
    pub variant: String,
    pub status: u16,
    pub line: usize,
}

/// `enum` 声明：用户自定义的枚举（错误类型、状态集合等）。
#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    /// 是否 `pub` 导出（默认私有，只能本模块用）。
    pub is_pub: bool,
    pub variants: Vec<String>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    /// 是否 `pub` 导出（默认私有，只能本模块用）。
    pub is_pub: bool,
    pub kind: TypeKind,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum TypeKind {
    Int {
        min: Option<i64>,
        max: Option<i64>,
    },
    Decimal {
        currency: String,
        scale: u32,
        min: Option<i64>,
        max: Option<i64>,
    },
    Id {
        entity: String,
    },
    Alias {
        target: String,
    },
}

#[derive(Debug, Clone)]
pub struct SchemaDecl {
    pub entity: String,
    /// 是否 `pub` 导出（`pub schema { ... }` 导出块内全部实体）。
    pub is_pub: bool,
    pub fields: Vec<SchemaField>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct SchemaField {
    pub name: String,
    pub ty: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct StateDecl {
    pub name: String,
    /// 是否 `pub` 导出（默认私有，只能本模块用）。
    pub is_pub: bool,
    pub variants: Vec<String>,
    pub transitions: Vec<TransitionEdge>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TransitionEdge {
    pub from: String,
    pub to: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct RuleDecl {
    pub name: String,
    /// 是否 `pub` 导出（默认私有，只能本模块用）。
    pub is_pub: bool,
    pub line: usize,
    /// `impl` 体解析出的语句序列（M2-1 起）。
    pub impl_body: Vec<crate::expr::Stmt>,
    pub params: Vec<Param>,
    pub return_type: Option<String>,
    pub intent: Option<String>,
    pub idempotency: Option<IdempotencyDecl>,
    pub context_bindings: Vec<ContextBinding>,
    pub contract: Option<ContractDecl>,
    pub effects: Vec<EffectDecl>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub default: Option<i64>,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct IdempotencyDecl {
    pub has_key: bool,
    pub key_fields: Vec<String>,
    pub has_replay_previous: bool,
    pub line: usize,
    pub appeared_after_context: bool,
}

#[derive(Debug, Clone)]
pub struct ContextBinding {
    pub name: String,
    pub expr_text: String,
    pub entity: Option<String>,
    pub method: Option<String>,
    /// 调用实参（名 → 表达式文本）。
    pub args: Vec<(String, String)>,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ContractDecl {
    pub requires: Vec<RequireDecl>,
    pub checks: Vec<String>,
    pub ensures: Vec<EnsureDecl>,
    pub after_refs: Vec<AfterRef>,
    pub err_ensures_preserves_before: bool,
}

/// 一条 `requires` 前提。
#[derive(Debug, Clone)]
pub struct RequireDecl {
    /// 原始文本。
    pub text: String,
    pub line: usize,
    /// 若该前提是 `a OP b` 形式的简单比较，则为 `Some`；否则为 `None`（静态不可判定）。
    pub comparison: Option<Comparison>,
}

/// 简单比较式。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    pub lhs: Operand,
    pub op: CmpOp,
    pub rhs: Operand,
}

/// 比较操作数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operand {
    /// 变量名或字段路径（如 `qty`、`sku_before.available_qty`）。
    Ident(String),
    /// 整数字面量。
    Literal(i64),
    /// 其他无法静态分析的表达式。
    Unsupported,
}

/// 比较运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmpOp {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
    Ne,
}

impl CmpOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            CmpOp::Ge => ">=",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Lt => "<",
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
        }
    }
}

/// 一条 `ensures` 约束。
#[derive(Debug, Clone)]
pub struct EnsureDecl {
    pub text: String,
    pub line: usize,
    /// 表达式包含 `result.is_err()`（失败路径分支）。
    pub is_err_branch: bool,
    /// 表达式引用了任一 `*_before` 快照。
    pub preserves_before: bool,
}

#[derive(Debug, Clone)]
pub struct AfterRef {
    pub base: String,
    pub field: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct EffectDecl {
    pub kind: String,
    pub target: String,
    pub max_rows: Option<u32>,
    pub versioned: bool,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TransitionCall {
    pub target_state: String,
    pub has_concurrency_guard: bool,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct DbWriteCall {
    pub entity: String,
    pub method: String,
    pub args: Vec<(String, String)>,
    pub is_write: bool,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct OutboxEnqueueCall {
    pub event_name: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct TransactionBlock {
    pub has_direct_return: bool,
    pub has_on_abort: bool,
    pub line: usize,
}
