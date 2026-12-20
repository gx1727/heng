//! 类型检查：E501 类型不匹配、E502 精炼约束违反、E503 未声明名称。
//!
//! v0.1 的类型系统是「规则性优先」的小型系统：
//! - 基础类型 + 精炼类型（`Int(min:, max:)`、`Decimal(cur:, scale:)`）；
//! - 领域 ID（`Id<Entity>`）与别名（`type A = B`）；
//! - 无用户自定义泛型、无隐式转换、无 null。

use std::collections::HashMap;

use crate::ast::{ProgramAst, TypeKind};
use crate::diagnostic::{codes, Diagnostic};

/// 内置类型名。
pub const BUILTIN_TYPES: &[&str] = &[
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

/// 类型表：由 `type` 声明、`schema` 实体与 `state` 声明构成。
pub struct TypeTable {
    pub types: HashMap<String, TypeKind>,
    pub schemas: HashMap<String, crate::ast::SchemaDecl>,
    /// `state` 声明的名字（状态是合法的字段类型）。
    pub states: Vec<String>,
}

pub fn build_type_table(ast: &ProgramAst) -> TypeTable {
    let mut types = HashMap::new();
    for t in &ast.types {
        types.insert(t.name.clone(), t.kind.clone());
    }
    let mut schemas = HashMap::new();
    for s in &ast.schemas {
        schemas.insert(s.entity.clone(), s.clone());
    }
    let states = ast.states.iter().map(|s| s.name.clone()).collect();
    TypeTable {
        types,
        schemas,
        states,
    }
}

impl TypeTable {
    /// 类型名是否已知（内置类型、已声明类型或 schema 实体）。
    pub fn knows(&self, name: &str) -> bool {
        BUILTIN_TYPES.contains(&name)
            || self.types.contains_key(name)
            || self.schemas.contains_key(name)
            || self.states.iter().any(|s| s == name)
    }

    /// 解析类型名中的泛型实参（`Option<Sku>` → `["Sku"]`）。
    pub fn generic_args(name: &str) -> Vec<String> {
        match (name.find('<'), name.rfind('>')) {
            (Some(open), Some(close)) if close > open => name[open + 1..close]
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// 解析别名的最终目标（跟随 `type A = B` 链）。
    pub fn resolve_alias<'a>(&'a self, name: &'a str) -> &'a str {
        let mut current = name;
        // 别名链不会很长；用步数上限避免自引用导致的死循环。
        for _ in 0..16 {
            match self.types.get(current) {
                Some(TypeKind::Alias { target }) => current = target,
                _ => return current,
            }
        }
        current
    }
}

/// 检查类型声明、schema 字段与 rule 参数的类型引用。
pub fn check_types(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    let table = build_type_table(ast);

    // ---- schema 字段类型 ----
    for schema in &ast.schemas {
        for field in &schema.fields {
            check_type_name(&table, &field.ty, &schema.entity, field.line, diags);
        }
    }

    // ---- 类型声明自身的合法性 ----
    for decl in &ast.types {
        match &decl.kind {
            TypeKind::Alias { target } => {
                if !table.knows(target) {
                    diags.push(Diagnostic::error(
                        codes::E501_TYPE_MISMATCH,
                        &decl.name,
                        decl.line,
                        format!("类型别名指向未知类型 '{}'", target),
                    ));
                }
            }
            TypeKind::Id { entity } => {
                if !table.schemas.contains_key(entity) {
                    diags.push(Diagnostic::error(
                        codes::E503_UNDECLARED_NAME,
                        &decl.name,
                        decl.line,
                        format!("Id<{}> 引用的实体未在 schema 中声明", entity),
                    ));
                }
            }
            TypeKind::Int { .. } | TypeKind::Decimal { .. } => {}
        }
    }

    // ---- rule 参数类型与默认值 ----
    for rule in &ast.rules {
        for param in &rule.params {
            check_type_name(&table, &param.ty, &rule.name, rule.line, diags);

            // 默认值违反精炼约束
            if let Some(default) = param.default {
                let resolved = table.resolve_alias(&param.ty);
                if let Some(TypeKind::Int { min, max }) = table.types.get(resolved) {
                    if min.map(|m| default < m).unwrap_or(false) {
                        diags.push(Diagnostic::error(
                            codes::E502_REFINEMENT_VIOLATION,
                            &rule.name,
                            rule.line,
                            format!(
                                "参数 '{}' 的默认值 {} 小于类型 '{}' 的下界 {}",
                                param.name,
                                default,
                                param.ty,
                                min.unwrap()
                            ),
                        ));
                    }
                    if max.map(|m| default > m).unwrap_or(false) {
                        diags.push(Diagnostic::error(
                            codes::E502_REFINEMENT_VIOLATION,
                            &rule.name,
                            rule.line,
                            format!(
                                "参数 '{}' 的默认值 {} 大于类型 '{}' 的上界 {}",
                                param.name,
                                default,
                                param.ty,
                                max.unwrap()
                            ),
                        ));
                    }
                }
            }
        }
    }
}

/// 检查一个类型名（可能带泛型实参）是否可解析。
fn check_type_name(
    table: &TypeTable,
    ty: &str,
    owner: &str,
    line: usize,
    diags: &mut Vec<Diagnostic>,
) {
    if ty.is_empty() {
        return;
    }
    let base = table.resolve_alias(ty);
    // 泛型实参
    for arg in TypeTable::generic_args(base) {
        if !table.knows(&arg) {
            diags.push(Diagnostic::error(
                codes::E503_UNDECLARED_NAME,
                owner,
                line,
                format!("泛型实参 '{}' 未声明", arg),
            ));
        }
    }
    // 基础类型名
    let bare = match base.find('<') {
        Some(i) => &base[..i],
        None => base,
    };
    if !table.knows(bare) {
        diags.push(Diagnostic::error(
            codes::E503_UNDECLARED_NAME,
            owner,
            line,
            format!("类型 '{}' 未声明", bare),
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_undeclared_param_type_e503() {
        let src = "rule A(x: MysteryType) { impl @ai {} }";
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn detects_undeclared_schema_field_type_e503() {
        let src = "schema { Sku { id: NotAType; } }";
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn detects_refinement_violation_in_default_e502() {
        let src = "type Quantity = Int(min: 1); rule A(qty: Quantity = 0) { impl @ai {} }";
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E502_REFINEMENT_VIOLATION));
    }

    #[test]
    fn detects_refinement_upper_bound_violation_e502() {
        let src = "type Qty = Int(min: 1, max: 10); rule A(q: Qty = 100) { impl @ai {} }";
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E502_REFINEMENT_VIOLATION));
    }

    #[test]
    fn known_types_pass() {
        let src = r#"
        type Quantity = Int(min: 1);
        type SkuId = Id<Sku>;
        schema { Sku { id: SkuId; } }
        rule A(qty: Quantity, id: SkuId, other: Option<Sku>, r: Result<Int, String>) { impl @ai {} }
        "#;
        let diags = check_source(src);
        assert!(diags.is_empty(), "得到 {:?}", diags);
    }

    #[test]
    fn alias_to_unknown_type_is_e501() {
        let src = "type A = Missing; rule A(x: A) { impl @ai {} }";
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E501_TYPE_MISMATCH));
    }

    #[test]
    fn id_entity_must_be_declared_in_schema() {
        let src = "type SkuId = Id<Sku>; rule A(id: SkuId) { impl @ai {} }";
        assert!(check_source(src)
            .iter()
            .any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }
}
