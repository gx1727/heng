//! HIR —— 类型解析后的程序模型。
//!
//! 契约、effects、状态机的语义**只在这里定义一次**；后端只是 HIR 的消费者。

use crate::ast::{ProgramAst, TypeKind};

#[derive(Debug, Clone, Default)]
pub struct HirProgram {
    pub types: Vec<HirType>,
    pub schemas: Vec<HirSchema>,
    pub states: Vec<HirState>,
    pub enums: Vec<HirEnum>,
    pub rules: Vec<HirRule>,
    pub functions: Vec<HirFunction>,
    pub services: Vec<HirService>,
}

/// 类型参数（`T` 或 `T: Numeric`）。
#[derive(Debug, Clone)]
pub struct HirTypeParam {
    pub name: String,
    pub constraint: Option<String>,
}

/// `function` 声明（纯计算单元）。
#[derive(Debug, Clone)]
pub struct HirFunction {
    pub name: String,
    pub line: usize,
    pub type_params: Vec<HirTypeParam>,
    pub params: Vec<HirParam>,
    pub return_type: Option<String>,
    pub intent: Option<String>,
    pub contract: HirContract,
    pub body: Vec<crate::expr::Stmt>,
    pub has_effects: bool,
    pub has_context: bool,
    pub has_idempotency: bool,
}

/// `service` 声明（HTTP 路由声明）。
#[derive(Debug, Clone)]
pub struct HirService {
    pub name: String,
    pub routes: Vec<HirRoute>,
}

/// 一条路由。
#[derive(Debug, Clone)]
pub struct HirRoute {
    pub method: String,
    pub path: String,
    /// 路径占位符名（按出现顺序）。
    pub path_params: Vec<String>,
    pub rule: String,
    pub response: Option<String>,
    pub bindings: Vec<HirBinding>,
    pub errors: Vec<HirErrorMapping>,
    pub line: usize,
}

/// 参数绑定。
#[derive(Debug, Clone)]
pub struct HirBinding {
    pub source: crate::ast::BindingSource,
    pub name: String,
    pub ty: String,
}

/// 错误变体 → 状态码。
#[derive(Debug, Clone)]
pub struct HirErrorMapping {
    pub variant: String,
    pub status: u16,
}

#[derive(Debug, Clone)]
pub struct HirType {
    pub name: String,
    pub kind: HirTypeKind,
}

#[derive(Debug, Clone)]
pub enum HirTypeKind {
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
    /// function 的类型参数（只存在于 `HirProgram.types`，不进 facts）。
    TypeParam {
        name: String,
    },
}

#[derive(Debug, Clone)]
pub struct HirSchema {
    pub entity: String,
    pub fields: Vec<HirField>,
}

#[derive(Debug, Clone)]
pub struct HirField {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Clone)]
pub struct HirState {
    pub name: String,
    pub variants: Vec<String>,
    /// 合法跃迁（from → to）。
    pub transitions: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct HirEnum {
    pub name: String,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct HirRule {
    pub name: String,
    pub params: Vec<HirParam>,
    pub return_type: Option<String>,
    pub intent: Option<String>,
    pub contract: HirContract,
    pub effects: Vec<HirEffect>,
    pub context: Vec<HirContextBinding>,
    pub body: Vec<crate::expr::Stmt>,
}

/// 契约三段式。
#[derive(Debug, Clone, Default)]
pub struct HirContract {
    pub requires: Vec<crate::ast::RequireDecl>,
    pub checks: Vec<String>,
    pub ensures: Vec<crate::ast::EnsureDecl>,
}

/// 声明的能力（读/写/事件）。
#[derive(Debug, Clone)]
pub struct HirEffect {
    pub kind: String,
    pub target: String,
}

/// context 绑定（只读快照）。
#[derive(Debug, Clone)]
pub struct HirContextBinding {
    pub name: String,
    pub entity: Option<String>,
    pub ty: Option<String>,
    /// 读取调用的方法名（`get` 等）。
    pub method: Option<String>,
    /// 读取调用的实参（名 → 表达式文本）。
    pub args: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct HirParam {
    pub name: String,
    pub ty: String,
}

/// 由 AST 构建 HIR：解析别名链，收集各类声明。
pub fn build_hir(ast: &ProgramAst) -> HirProgram {
    let mut program = HirProgram::default();

    for t in &ast.types {
        program.types.push(HirType {
            name: t.name.clone(),
            kind: resolve_kind(&t.name, &t.kind, ast, 0),
        });
    }
    for s in &ast.schemas {
        program.schemas.push(HirSchema {
            entity: s.entity.clone(),
            fields: s
                .fields
                .iter()
                .map(|f| HirField {
                    name: f.name.clone(),
                    ty: f.ty.clone(),
                })
                .collect(),
        });
    }
    for s in &ast.states {
        program.states.push(HirState {
            name: s.name.clone(),
            variants: s.variants.clone(),
            transitions: s
                .transitions
                .iter()
                .map(|t| (t.from.clone(), t.to.clone()))
                .collect(),
        });
    }
    for e in &ast.enums {
        program.enums.push(HirEnum {
            name: e.name.clone(),
            variants: e.variants.clone(),
        });
    }
    for r in &ast.rules {
        program.rules.push(HirRule {
            name: r.name.clone(),
            params: r
                .params
                .iter()
                .map(|p| HirParam {
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                })
                .collect(),
            return_type: r.return_type.clone(),
            intent: r.intent.clone(),
            contract: HirContract {
                requires: r
                    .contract
                    .as_ref()
                    .map(|c| c.requires.clone())
                    .unwrap_or_default(),
                checks: r
                    .contract
                    .as_ref()
                    .map(|c| c.checks.clone())
                    .unwrap_or_default(),
                ensures: r
                    .contract
                    .as_ref()
                    .map(|c| c.ensures.clone())
                    .unwrap_or_default(),
            },
            effects: r
                .effects
                .iter()
                .map(|e| HirEffect {
                    kind: e.kind.clone(),
                    target: e.target.clone(),
                })
                .collect(),
            context: r
                .context_bindings
                .iter()
                .map(|c| HirContextBinding {
                    name: c.name.clone(),
                    entity: c.entity.clone(),
                    ty: None,
                    method: c.method.clone(),
                    args: c.args.clone(),
                })
                .collect(),
            body: r.impl_body.clone(),
        });
    }
    for f in &ast.functions {
        program.functions.push(HirFunction {
            name: f.name.clone(),
            line: f.line,
            type_params: f
                .type_params
                .iter()
                .map(|p| HirTypeParam {
                    name: p.name.clone(),
                    constraint: p.constraint.clone(),
                })
                .collect(),
            params: f
                .params
                .iter()
                .map(|p| HirParam {
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                })
                .collect(),
            return_type: f.return_type.clone(),
            intent: f.intent.clone(),
            contract: HirContract {
                requires: f
                    .contract
                    .as_ref()
                    .map(|c| c.requires.clone())
                    .unwrap_or_default(),
                checks: f
                    .contract
                    .as_ref()
                    .map(|c| c.checks.clone())
                    .unwrap_or_default(),
                ensures: f
                    .contract
                    .as_ref()
                    .map(|c| c.ensures.clone())
                    .unwrap_or_default(),
            },
            body: f.impl_body.clone(),
            has_effects: f.has_effects,
            has_context: f.has_context,
            has_idempotency: f.has_idempotency,
        });
    }
    for s in &ast.services {
        program.services.push(HirService {
            name: s.name.clone(),
            routes: s
                .routes
                .iter()
                .map(|r| HirRoute {
                    method: r.method.clone(),
                    path: r.path.clone(),
                    path_params: path_placeholders(&r.path),
                    rule: r.rule.clone(),
                    response: r.response.clone(),
                    bindings: r
                        .bindings
                        .iter()
                        .map(|b| HirBinding {
                            source: b.source,
                            name: b.name.clone(),
                            ty: b.ty.clone(),
                        })
                        .collect(),
                    errors: r
                        .errors
                        .iter()
                        .map(|e| HirErrorMapping {
                            variant: e.variant.clone(),
                            status: e.status,
                        })
                        .collect(),
                    line: r.line,
                })
                .collect(),
        });
    }
    // 把 function 的类型参数登记为 `TypeParam`，让 `rust_type_name` 映射成裸名
    // （登记只发生在 HIR；facts 由 AST 抽，不含类型参数）。
    for f in &ast.functions {
        for p in &f.type_params {
            if !program.types.iter().any(|t| t.name == p.name) {
                program.types.push(HirType {
                    name: p.name.clone(),
                    kind: HirTypeKind::TypeParam {
                        name: p.name.clone(),
                    },
                });
            }
        }
    }

    // 归一化：HIR 之后只看裸名（限定前缀在 AST 层由 modules 检查消费）。
    let qualifiers = crate::normalize::qualifiers_of(ast);
    crate::normalize::normalize_hir(&mut program, &qualifiers);
    program
}

/// 从路径模板中取出占位符名（按出现顺序）。
fn path_placeholders(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                out.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out
}

/// 解析别名链，得到类型的最终形态。
fn resolve_kind(name: &str, kind: &TypeKind, ast: &ProgramAst, depth: usize) -> HirTypeKind {
    if depth > 16 {
        return HirTypeKind::Alias {
            target: name.to_string(),
        };
    }
    match kind {
        TypeKind::Int { min, max } => HirTypeKind::Int {
            min: *min,
            max: *max,
        },
        TypeKind::Decimal {
            currency,
            scale,
            min,
            max,
        } => HirTypeKind::Decimal {
            currency: currency.clone(),
            scale: *scale,
            min: *min,
            max: *max,
        },
        TypeKind::Id { entity } => HirTypeKind::Id {
            entity: entity.clone(),
        },
        TypeKind::Alias { target } => match ast.types.iter().find(|t| &t.name == target) {
            Some(next) => resolve_kind(&next.name, &next.kind, ast, depth + 1),
            None => HirTypeKind::Alias {
                target: target.clone(),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn hir(src: &str) -> HirProgram {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        build_hir(&ast)
    }

    #[test]
    fn resolves_alias_chain() {
        let h = hir("type A = B; type B = Int(min: 1, max: 9);");
        assert_eq!(h.types.len(), 2);
        assert_eq!(h.types[0].name, "A");
        assert!(matches!(
            h.types[0].kind,
            HirTypeKind::Int {
                min: Some(1),
                max: Some(9)
            }
        ));
    }

    #[test]
    fn collects_schemas_states_enums() {
        let h = hir("schema { Sku { id: SkuId; } } state S { A; B; } enum E { X; }");
        assert_eq!(h.schemas.len(), 1);
        assert_eq!(h.schemas[0].entity, "Sku");
        assert_eq!(h.schemas[0].fields.len(), 1);
        assert_eq!(h.states.len(), 1);
        assert_eq!(h.states[0].variants.len(), 2);
        assert_eq!(h.enums.len(), 1);
        assert_eq!(h.enums[0].name, "E");
    }

    #[test]
    fn keeps_rule_signature() {
        let h = hir("rule R(a: SkuId, b: Quantity): Result<S, E> { impl @ai {} }");
        assert_eq!(h.rules.len(), 1);
        assert_eq!(h.rules[0].params.len(), 2);
        assert_eq!(h.rules[0].params[1].ty, "Quantity");
        assert_eq!(h.rules[0].return_type.as_deref(), Some("Result<S, E>"));
    }

    #[test]
    fn alias_cycle_does_not_hang() {
        let h = hir("type A = B; type B = A;");
        assert_eq!(h.types.len(), 2);
    }
}
