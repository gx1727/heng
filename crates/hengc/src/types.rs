//! 类型检查（跨文件）：只看程序事实，不看 AST。
//!
//! 增量检查要求跨文件检查能脱离 AST 运行——缓存里存的是事实表。

use std::collections::HashMap;

use crate::diagnostic::{codes, Diagnostic};
use crate::facts::{interval_of, known_type, ProgramFacts, TypeFactKind};

/// 类型表（由事实构造）。
pub struct TypeTable {
    pub types: HashMap<String, TypeFactKind>,
    pub schemas: Vec<String>,
}

/// 由事实构造类型表。
pub fn build_type_table(facts: &ProgramFacts) -> TypeTable {
    let mut types = HashMap::new();
    for t in &facts.types {
        types.insert(t.name.clone(), t.kind.clone());
    }
    let schemas = facts.schemas.iter().map(|s| s.entity.clone()).collect();
    TypeTable { types, schemas }
}

/// 检查类型声明、schema 字段与 rule 参数的类型引用。
pub fn check_types(facts: &ProgramFacts, diags: &mut Vec<Diagnostic>) {
    let table = build_type_table(facts);

    // ---- schema 字段类型 ----
    for schema in &facts.schemas {
        for f in &schema.fields {
            check_type_name(facts, &table, &f.ty, &schema.entity, f.line, diags);
        }
    }

    // ---- 类型声明自身的合法性 ----
    for decl in &facts.types {
        match &decl.kind {
            TypeFactKind::Alias { target } => {
                if !known_type(facts, target) {
                    diags.push(Diagnostic::error(
                        codes::E501_TYPE_MISMATCH,
                        &decl.name,
                        decl.line,
                        format!("类型别名指向未知类型 '{}'", target),
                    ));
                }
            }
            TypeFactKind::Id { entity } => {
                if !table.schemas.iter().any(|s| s == entity) {
                    diags.push(Diagnostic::error(
                        codes::E503_UNDECLARED_NAME,
                        &decl.name,
                        decl.line,
                        format!("Id<{}> 引用的实体未在 schema 中声明", entity),
                    ));
                }
            }
            _ => {}
        }
    }

    // ---- rule 参数类型与默认值 ----
    for rule in &facts.rules {
        for p in &rule.params {
            let (pname, pty, default) = (&p.name, &p.ty, &p.default);
            check_type_name(facts, &table, pty, &rule.name, p.line, diags);
            // 默认值违反精炼约束
            if let Some(d) = default {
                if let Some((min, max)) = interval_of(facts, pty) {
                    if min.map(|m| *d < m).unwrap_or(false) {
                        diags.push(Diagnostic::error(
                            codes::E502_REFINEMENT_VIOLATION,
                            &rule.name,
                            p.line,
                            format!(
                                "参数 '{}' 的默认值 {} 小于类型 '{}' 的下界 {}",
                                pname,
                                d,
                                pty,
                                min.unwrap()
                            ),
                        ));
                    }
                    if max.map(|m| *d > m).unwrap_or(false) {
                        diags.push(Diagnostic::error(
                            codes::E502_REFINEMENT_VIOLATION,
                            &rule.name,
                            p.line,
                            format!(
                                "参数 '{}' 的默认值 {} 大于类型 '{}' 的上界 {}",
                                pname,
                                d,
                                pty,
                                max.unwrap()
                            ),
                        ));
                    }
                }
            }
        }
    }
}

/// 检查一个类型名是否可解析。
fn check_type_name(
    facts: &ProgramFacts,
    table: &TypeTable,
    ty: &str,
    owner: &str,
    line: usize,
    diags: &mut Vec<Diagnostic>,
) {
    if ty.is_empty() {
        return;
    }
    let base = ty.split('<').next().unwrap_or(ty);
    // 泛型实参
    if let (Some(open), Some(close)) = (ty.find('<'), ty.rfind('>')) {
        if close > open {
            for arg in ty[open + 1..close].split(',') {
                let arg = arg.trim();
                if !arg.is_empty() && !known_type(facts, arg) {
                    diags.push(Diagnostic::error(
                        codes::E503_UNDECLARED_NAME,
                        owner,
                        line,
                        format!("泛型实参 '{}' 未声明", arg),
                    ));
                }
            }
        }
    }
    if !known_type(facts, base) {
        diags.push(Diagnostic::error(
            codes::E503_UNDECLARED_NAME,
            owner,
            line,
            format!("类型 '{}' 未声明", base),
        ));
    }
    // 别名指向未知类型
    if let Some(TypeFactKind::Alias { target }) = table.types.get(base) {
        if !known_type(facts, target) {
            diags.push(Diagnostic::error(
                codes::E501_TYPE_MISMATCH,
                owner,
                line,
                format!("类型别名指向未知类型 '{}'", target),
            ));
        }
    }
    let _ = interval_of(facts, base);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::facts_of;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn facts(src: &str) -> ProgramFacts {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        facts_of(&ast)
    }

    fn check(src: &str) -> Vec<Diagnostic> {
        let mut d = Vec::new();
        check_types(&facts(src), &mut d);
        d
    }

    #[test]
    fn detects_undeclared_param_type_e503() {
        let d = check("rule A(x: MysteryType) { impl @ai {} }");
        assert!(d.iter().any(|x| x.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn detects_undeclared_schema_field_type_e503() {
        let d = check("schema { Sku { id: NotAType; } }");
        assert!(d.iter().any(|x| x.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn detects_refinement_violation_in_default_e502() {
        let d = check("type Quantity = Int(min: 1); rule A(qty: Quantity = 0) { impl @ai {} }");
        assert!(d.iter().any(|x| x.code == codes::E502_REFINEMENT_VIOLATION));
    }

    #[test]
    fn detects_refinement_upper_bound_violation_e502() {
        let d = check("type Qty = Int(min: 1, max: 10); rule A(q: Qty = 100) { impl @ai {} }");
        assert!(d.iter().any(|x| x.code == codes::E502_REFINEMENT_VIOLATION));
    }

    #[test]
    fn known_types_pass() {
        let d = check(
            "type Quantity = Int(min: 1);
             type SkuId = Id<Sku>;
             schema { Sku { id: SkuId; } }
             rule A(qty: Quantity, id: SkuId, other: Option<Sku>, r: Result<Int, String>) { impl @ai {} }",
        );
        assert!(d.is_empty(), "{:?}", d);
    }

    #[test]
    fn alias_to_unknown_type_is_e501() {
        let d = check("type A = Missing; rule A(x: A) { impl @ai {} }");
        assert!(d.iter().any(|x| x.code == codes::E501_TYPE_MISMATCH));
    }

    #[test]
    fn id_entity_must_be_declared_in_schema() {
        let d = check("type SkuId = Id<Sku>; rule A(id: SkuId) { impl @ai {} }");
        assert!(d.iter().any(|x| x.code == codes::E503_UNDECLARED_NAME));
    }
}
