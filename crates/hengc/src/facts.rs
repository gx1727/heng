//! 程序事实：可序列化的跨文件摘要。
//!
//! 增量检查靠它——文件缓存里存的是「事实 + 文件内诊断」，
//! 跨文件检查只跑事实表，不需要重新解析。

use serde::{Deserialize, Serialize};

use crate::ast::{Comparison, ProgramAst};

/// 一个程序的全部跨文件事实。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProgramFacts {
    pub types: Vec<TypeFact>,
    pub states: Vec<StateFact>,
    pub schemas: Vec<SchemaFact>,
    pub rules: Vec<RuleFact>,
}

/// 类型声明的事实。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeFact {
    pub name: String,
    pub kind: TypeFactKind,
    pub line: usize,
}

/// 类型的最终形态（别名已折叠）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TypeFactKind {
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

/// 状态机的事实。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateFact {
    pub name: String,
    pub transitions: Vec<(String, String)>,
}

/// schema 实体的事实。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchemaFact {
    pub entity: String,
    pub fields: Vec<FieldFact>,
}

/// schema 的一个字段。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldFact {
    pub name: String,
    pub ty: String,
    pub line: usize,
}

/// rule 的事实（跨文件检查需要的部分）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleFact {
    pub name: String,
    pub params: Vec<ParamFact>,
    /// 全部前提：(原文, 行号, 可解析的比较式)
    pub requires: Vec<(String, usize, Option<Comparison>)>,
    /// context 绑定的名字（只读快照）。
    pub context: Vec<String>,
    /// (目标状态, 行号)
    pub transitions: Vec<(String, usize)>,
}

/// rule 的一个参数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamFact {
    pub name: String,
    pub ty: String,
    pub default: Option<i64>,
    pub line: usize,
}

/// 从 AST 抽出事实。
pub fn facts_of(ast: &ProgramAst) -> ProgramFacts {
    let mut facts = facts_of_raw(ast);
    let qualifiers = crate::normalize::qualifiers_of(ast);
    crate::normalize::normalize_facts(&mut facts, &qualifiers);
    facts
}

/// 未经归一化的事实抽取（内部用；对外请用 `facts_of`）。
fn facts_of_raw(ast: &ProgramAst) -> ProgramFacts {
    ProgramFacts {
        types: ast
            .types
            .iter()
            .map(|t| TypeFact {
                name: t.name.clone(),
                line: t.line,
                kind: match &t.kind {
                    crate::ast::TypeKind::Int { min, max } => TypeFactKind::Int {
                        min: *min,
                        max: *max,
                    },
                    crate::ast::TypeKind::Decimal {
                        currency,
                        scale,
                        min,
                        max,
                    } => TypeFactKind::Decimal {
                        currency: currency.clone(),
                        scale: *scale,
                        min: *min,
                        max: *max,
                    },
                    crate::ast::TypeKind::Id { entity } => TypeFactKind::Id {
                        entity: entity.clone(),
                    },
                    crate::ast::TypeKind::Alias { target } => TypeFactKind::Alias {
                        target: target.clone(),
                    },
                },
            })
            .collect(),
        states: ast
            .states
            .iter()
            .map(|s| StateFact {
                name: s.name.clone(),
                transitions: s
                    .transitions
                    .iter()
                    .map(|t| (t.from.clone(), t.to.clone()))
                    .collect(),
            })
            .collect(),
        schemas: ast
            .schemas
            .iter()
            .map(|s| SchemaFact {
                entity: s.entity.clone(),
                fields: s
                    .fields
                    .iter()
                    .map(|f| FieldFact {
                        name: f.name.clone(),
                        ty: f.ty.clone(),
                        line: f.line,
                    })
                    .collect(),
            })
            .collect(),
        rules: ast
            .rules
            .iter()
            .map(|r| RuleFact {
                name: r.name.clone(),
                params: r
                    .params
                    .iter()
                    .map(|p| ParamFact {
                        name: p.name.clone(),
                        ty: p.ty.clone(),
                        default: p.default,
                        line: p.line,
                    })
                    .collect(),
                requires: r
                    .contract
                    .as_ref()
                    .map(|c| {
                        c.requires
                            .iter()
                            .map(|q| (q.text.clone(), q.line, q.comparison.clone()))
                            .collect()
                    })
                    .unwrap_or_default(),
                context: r.context_bindings.iter().map(|c| c.name.clone()).collect(),
                transitions: crate::checks::extract::collect_transition_calls(&r.impl_body)
                    .into_iter()
                    .map(|t| (t.target_state, t.line))
                    .collect(),
            })
            .collect(),
    }
}

/// 合并多个文件的事实。
pub fn merge(facts: Vec<ProgramFacts>) -> ProgramFacts {
    let mut out = ProgramFacts {
        types: Vec::new(),
        states: Vec::new(),
        schemas: Vec::new(),
        rules: Vec::new(),
    };
    for f in facts {
        out.types.extend(f.types);
        out.states.extend(f.states);
        out.schemas.extend(f.schemas);
        out.rules.extend(f.rules);
    }
    out
}

/// 在事实表里解析类型名的取值区间（非数值类型返回 `None`）。
pub fn interval_of(facts: &ProgramFacts, ty: &str) -> Option<(Option<i64>, Option<i64>)> {
    let mut current = ty.to_string();
    for _ in 0..16 {
        let t = facts.types.iter().find(|t| t.name == current)?;
        match &t.kind {
            TypeFactKind::Int { min, max } => return Some((*min, *max)),
            TypeFactKind::Decimal { min, max, .. } => return Some((*min, *max)),
            TypeFactKind::Alias { target } => current = target.clone(),
            TypeFactKind::Id { .. } => return None,
        }
    }
    None
}

/// 类型名是否已知（内置类型、已声明类型、状态、枚举或 schema 实体）。
pub fn known_type(facts: &ProgramFacts, ty: &str) -> bool {
    const BUILTIN: &[&str] = &[
        "Int",
        "UInt",
        "Bool",
        "String",
        "Bytes",
        "Decimal",
        "Timestamp",
        "Duration",
        "Option",
        "Result",
        "List",
        "Map",
        "Id",
    ];
    let base = ty.split('<').next().unwrap_or(ty);
    BUILTIN.contains(&base)
        || facts.types.iter().any(|t| t.name == base)
        || facts.states.iter().any(|s| s.name == base)
        || facts.schemas.iter().any(|s| s.entity == base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn facts(src: &str) -> ProgramFacts {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        facts_of(&ast)
    }

    #[test]
    fn facts_capture_types_states_and_rules() {
        let f = facts(
            "type SkuId = Id<Sku>;
             state S { A; B; transitions { A -> B; } }
             schema { Sku { id: SkuId; } }
             rule R(sku_id: SkuId) { impl @ai { transition(cur, S.B, expected_version: v); } }",
        );
        assert_eq!(f.types.len(), 1);
        assert_eq!(f.states.len(), 1);
        assert_eq!(f.states[0].transitions.len(), 1);
        assert_eq!(f.schemas.len(), 1);
        assert_eq!(f.rules.len(), 1);
        assert_eq!(f.rules[0].params[0].name, "sku_id");
        assert_eq!(f.rules[0].transitions[0].0, "S.B");
    }

    #[test]
    fn facts_merge_unions_declarations() {
        let a = facts("type A = Int;");
        let b = facts("type B = Int; state S { X; }");
        let m = merge(vec![a, b]);
        assert_eq!(m.types.len(), 2);
        assert_eq!(m.states.len(), 1);
    }

    #[test]
    fn facts_roundtrip_through_json() {
        let f = facts(
            "type Q = Int(min: 1); rule R(q: Q) { contract { requires(q >= 1); } impl @ai {} }",
        );
        let s = serde_json::to_string(&f).unwrap();
        let back: ProgramFacts = serde_json::from_str(&s).unwrap();
        assert_eq!(back.types.len(), f.types.len());
        assert_eq!(back.rules.len(), f.rules.len());
        assert_eq!(back.rules[0].requires.len(), 1);
        assert_eq!(back.rules[0].requires[0].1, 1);
    }

    #[test]
    fn interval_follows_alias_chain() {
        let f = facts("type A = B; type B = Int(min: 3, max: 7);");
        assert_eq!(interval_of(&f, "A"), Some((Some(3), Some(7))));
    }
}
