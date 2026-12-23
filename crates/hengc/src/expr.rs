//! Heng 的表达式与语句 AST。
//!
//! v0.1 的表达式是「无副作用语义的纯结构」：调用、方法调用、字段访问等
//! 的**副作用语义**由 `effects` 白名单在检查期判定，AST 本身只描述结构。

/// 表达式。
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    IntLiteral(i64),
    StringLiteral(String),
    BoolLiteral(bool),
    /// 路径：`ReservationStatus.Reserved`、`ReserveError.Conflict`。
    Path {
        segments: Vec<String>,
    },
    /// 裸标识符。
    Ident(String),
    /// 字段访问：`base.name`。
    Field {
        base: Box<Expr>,
        name: String,
    },
    /// 函数调用。
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    /// 方法调用：`receiver.method(args)`。
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Arg>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Unary {
        op: UnOp,
        operand: Box<Expr>,
    },
    /// `match (scrutinee) { pattern => body, ... }`
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    /// `if cond { ... } else { ... }`（作为表达式）。
    If {
        cond: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Option<Box<Expr>>,
    },
    /// 语句块。
    Block {
        stmts: Vec<Stmt>,
    },
    /// `expr or raise E` / `expr or { ... }` —— 错误传播。
    Or {
        expr: Box<Expr>,
        handler: OrHandler,
    },
    /// 整型区间：`0..n`。
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
    },
}

impl Expr {
    /// 若本表达式是路径，返回路径各段。
    pub fn path(&self) -> Option<&[String]> {
        match self {
            Expr::Path { segments } => Some(segments),
            _ => None,
        }
    }
}

/// 调用实参。
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Positional(Expr),
    Named { name: String, value: Expr },
}

/// `or` 的处理分支。
#[derive(Debug, Clone, PartialEq)]
pub enum OrHandler {
    /// `or raise E`
    Raise { error: Box<Expr> },
    /// `or { ... }`
    Block(Block),
}

/// 语句块。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

/// `match` 分支。
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: MatchBody,
}

/// match 分支体：表达式或语句。
#[derive(Debug, Clone, PartialEq)]
pub enum MatchBody {
    Expr(Expr),
    Stmt(Stmt),
}

/// `match` 模式。
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// `_`
    Wildcard,
    /// 裸绑定：`s`
    Binding(String),
    /// 整数字面量。
    IntLiteral(i64),
    /// 变体：`Some(s)` / `None`
    Variant {
        path: Vec<String>,
        binding: Option<String>,
    },
}

/// 二元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// 一元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

/// 语句。
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `let name[: Type] = init;`
    Let {
        name: String,
        ty: Option<String>,
        init: Expr,
        line: usize,
    },
    /// 表达式语句。
    Expr { expr: Expr, line: usize },
    /// `return [value];`
    Return { value: Option<Expr>, line: usize },
    /// `raise E;`
    Raise { error: Expr, line: usize },
    /// `transaction { ... } on_abort(..) { ... }`
    Transaction {
        body: Vec<Stmt>,
        on_abort: Option<Block>,
        /// `on_abort(...)` 的参数名（错误值绑定名）。
        on_abort_param: Option<String>,
        line: usize,
    },
    /// `while (cond) { ... }`
    While {
        cond: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    /// `for <var> in <iter> { ... }`
    For {
        var: String,
        iter: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    /// `break;`
    Break { line: usize },
    /// `continue;`
    Continue { line: usize },
    /// 赋值：`x = expr;`
    Assign {
        name: String,
        value: Expr,
        line: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expr_path_extracts_segments() {
        let e = Expr::Path {
            segments: vec!["ReservationStatus".into(), "Reserved".into()],
        };
        assert_eq!(
            e.path(),
            Some(&["ReservationStatus".to_string(), "Reserved".to_string()][..])
        );
    }

    #[test]
    fn expr_path_is_none_for_non_path() {
        assert!(Expr::Ident("x".into()).path().is_none());
    }
}
