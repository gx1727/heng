//! 契约蕴含分析：判断一条 `requires` 前提是恒真、永假，还是需运行时断言。
//!
//! 语义前提：**精炼类型是值域保证**。若参数类型为 `Int(min: 1)`，
//! 则被调方可假设该参数 `≥ 1`。因此：
//! - 前提被类型区间完全蕴含 → `Satisfied`（冗余，可删）；
//! - 前提与类型区间矛盾 → `Unsatisfiable`（前提永不成立）；
//! - 其余 → `Runtime`（需在入口做运行时断言，M2 由后端插入）。

use std::collections::HashMap;

use crate::ast::{CmpOp, Comparison, Operand, ProgramAst, RuleDecl, TypeKind};

/// 判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 被参数类型的区间完全蕴含（前提恒真，冗余）。
    Satisfied,
    /// 与参数类型的区间矛盾（前提永不成立）。
    Unsatisfiable,
    /// 静态不可判定，需运行时断言。
    Runtime,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Satisfied => "satisfied",
            Verdict::Unsatisfiable => "unsatisfiable",
            Verdict::Runtime => "runtime",
        }
    }
}

/// 闭区间（端点缺省表示无界）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

impl Interval {
    pub fn contains(&self, v: i64) -> bool {
        self.min.map(|m| v >= m).unwrap_or(true) && self.max.map(|m| v <= m).unwrap_or(true)
    }
}

/// 收集 rule 各参数的取值区间。
pub fn rule_param_intervals(rule: &RuleDecl, ast: &ProgramAst) -> HashMap<String, Interval> {
    let mut out = HashMap::new();
    for p in &rule.params {
        if let Some(iv) = type_interval(&p.ty, ast) {
            out.insert(p.name.clone(), iv);
        }
    }
    out
}

/// 解析一个类型名对应的取值区间；非数值类型返回 `None`。
pub fn type_interval(ty: &str, ast: &ProgramAst) -> Option<Interval> {
    let qualifiers = crate::normalize::qualifiers_of(ast);
    let mut current = crate::normalize::strip_type_qualifiers(ty, &qualifiers);
    // 跟随别名链（步数上限防止自引用）。
    for _ in 0..16 {
        let decl = ast.types.iter().find(|t| t.name == current)?;
        match &decl.kind {
            TypeKind::Alias { target } => {
                current = crate::normalize::strip_type_qualifiers(target, &qualifiers)
            }
            TypeKind::Int { min, max } => {
                return Some(Interval {
                    min: *min,
                    max: *max,
                })
            }
            TypeKind::Decimal { min, max, .. } => {
                return Some(Interval {
                    min: *min,
                    max: *max,
                })
            }
            TypeKind::Id { .. } => return None,
        }
    }
    None
}

/// 解析 HIR 中一个类型名对应的取值区间；非数值类型返回 `None`。
pub fn type_interval_hir(ty: &str, hir: &crate::hir::HirProgram) -> Option<Interval> {
    let mut current = ty.to_string();
    for _ in 0..16 {
        let t = hir.types.iter().find(|t| t.name == current)?;
        match &t.kind {
            crate::hir::HirTypeKind::Int { min, max } => {
                return Some(Interval {
                    min: *min,
                    max: *max,
                })
            }
            crate::hir::HirTypeKind::Decimal { min, max, .. } => {
                return Some(Interval {
                    min: *min,
                    max: *max,
                })
            }
            crate::hir::HirTypeKind::Alias { target } => current = target.clone(),
            crate::hir::HirTypeKind::Id { .. } | crate::hir::HirTypeKind::TypeParam { .. } => {
                return None
            }
        }
    }
    None
}

/// 收集 HIR rule 各参数的取值区间。
pub fn hir_param_intervals(
    hir: &crate::hir::HirProgram,
    params: &[crate::hir::HirParam],
) -> HashMap<String, Interval> {
    let mut out = HashMap::new();
    for p in params {
        if let Some(iv) = type_interval_hir(&p.ty, hir) {
            out.insert(p.name.clone(), iv);
        }
    }
    out
}

/// 取一个操作数的区间；无法确定时返回 `None`。
pub fn operand_interval(op: &Operand, intervals: &HashMap<String, Interval>) -> Option<Interval> {
    match op {
        Operand::Ident(name) => intervals.get(name).copied(),
        Operand::Literal(_) => None,
        Operand::Unsupported => None,
    }
}

/// 判定一条比较式的前提。
pub fn classify(cmp: &Comparison, intervals: &HashMap<String, Interval>) -> Verdict {
    match (&cmp.lhs, &cmp.rhs) {
        (Operand::Ident(name), Operand::Literal(c)) => match intervals.get(name) {
            Some(iv) => compare_with_literal(*iv, cmp.op, *c),
            None => Verdict::Runtime,
        },
        (Operand::Literal(c), Operand::Ident(name)) => match intervals.get(name) {
            // 反向比较：把 `c OP x` 转换为 `x OP' c`。
            Some(iv) => compare_with_literal(*iv, flip(cmp.op), *c),
            None => Verdict::Runtime,
        },
        _ => Verdict::Runtime,
    }
}

/// 把比较运算符反向。
fn flip(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Ge => CmpOp::Le,
        CmpOp::Le => CmpOp::Ge,
        CmpOp::Gt => CmpOp::Lt,
        CmpOp::Lt => CmpOp::Gt,
        CmpOp::Eq => CmpOp::Eq,
        CmpOp::Ne => CmpOp::Ne,
    }
}

/// 用参数区间判定 `x OP c`。
fn compare_with_literal(iv: Interval, op: CmpOp, c: i64) -> Verdict {
    match op {
        CmpOp::Ge => {
            if iv.min.map(|m| m >= c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.max.map(|m| m < c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Le => {
            if iv.max.map(|m| m <= c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.min.map(|m| m > c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Gt => {
            if iv.min.map(|m| m > c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.max.map(|m| m <= c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Lt => {
            if iv.max.map(|m| m < c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.min.map(|m| m >= c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Eq => {
            if iv.min == Some(c) && iv.max == Some(c) {
                Verdict::Satisfied
            } else if !iv.contains(c) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Ne => Verdict::Runtime,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iv(min: Option<i64>, max: Option<i64>) -> Interval {
        Interval { min, max }
    }

    fn cmp(lhs: Operand, op: CmpOp, rhs: Operand) -> Comparison {
        Comparison { lhs, op, rhs }
    }

    fn ident(name: &str) -> Operand {
        Operand::Ident(name.to_string())
    }

    #[test]
    fn lower_bound_satisfied_by_type() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(1), None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Ge, Operand::Literal(1)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn lower_bound_stronger_than_type_is_runtime() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(1), None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Ge, Operand::Literal(5)), &m),
            Verdict::Runtime
        );
    }

    #[test]
    fn contradictory_bound_is_unsatisfiable() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(0), None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Le, Operand::Literal(-1)), &m),
            Verdict::Unsatisfiable
        );
    }

    #[test]
    fn unbounded_type_is_runtime() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(None, None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Ge, Operand::Literal(1)), &m),
            Verdict::Runtime
        );
    }

    #[test]
    fn upper_bound_satisfied_by_type() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(None, Some(100)));
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Le, Operand::Literal(100)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn strict_inequality_uses_strict_bounds() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(Some(0), Some(10)));
        // min=0 不蕴含 n > 0（n 可能为 0）
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Gt, Operand::Literal(0)), &m),
            Verdict::Runtime
        );
        // max=10 也不蕴含 n < 10（n 可能恰为 10）
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Lt, Operand::Literal(10)), &m),
            Verdict::Runtime
        );
        // 但 max=10 蕴含 n <= 10
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Le, Operand::Literal(10)), &m),
            Verdict::Satisfied
        );
        // n < 11 由 max=10 蕴含
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Lt, Operand::Literal(11)), &m),
            Verdict::Satisfied
        );
        // min=0 蕴含 n >= 0
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Ge, Operand::Literal(0)), &m),
            Verdict::Satisfied
        );
        // n > -1 由 min=0 蕴含
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Gt, Operand::Literal(-1)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn equality_with_degenerate_interval_is_satisfied() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(Some(5), Some(5)));
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Eq, Operand::Literal(5)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn equality_outside_interval_is_unsatisfiable() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(Some(0), Some(10)));
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Eq, Operand::Literal(50)), &m),
            Verdict::Unsatisfiable
        );
    }

    #[test]
    fn unknown_operand_is_runtime() {
        let m = HashMap::new();
        assert_eq!(
            classify(&cmp(ident("other"), CmpOp::Ge, Operand::Literal(1)), &m),
            Verdict::Runtime
        );
    }

    #[test]
    fn reversed_comparison_is_flipped() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(1), None));
        // `1 <= qty` 等价于 `qty >= 1`，被类型蕴含。
        assert_eq!(
            classify(&cmp(Operand::Literal(1), CmpOp::Le, ident("qty")), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn alias_chain_resolves_to_interval() {
        let mut ast = ProgramAst::default();
        ast.types.push(crate::ast::TypeDecl {
            is_pub: false,
            name: "A".to_string(),
            kind: TypeKind::Alias {
                target: "B".to_string(),
            },
            line: 1,
        });
        ast.types.push(crate::ast::TypeDecl {
            is_pub: false,
            name: "B".to_string(),
            kind: TypeKind::Int {
                min: Some(1),
                max: None,
            },
            line: 2,
        });
        assert_eq!(
            type_interval("A", &ast),
            Some(Interval {
                min: Some(1),
                max: None
            })
        );
    }

    #[test]
    fn decimal_type_uses_its_own_bounds() {
        let mut ast = ProgramAst::default();
        ast.types.push(crate::ast::TypeDecl {
            is_pub: false,
            name: "Amount".to_string(),
            kind: TypeKind::Decimal {
                currency: "CNY".to_string(),
                scale: 2,
                min: Some(0),
                max: None,
            },
            line: 1,
        });
        assert_eq!(
            type_interval("Amount", &ast),
            Some(Interval {
                min: Some(0),
                max: None
            })
        );
    }
}
