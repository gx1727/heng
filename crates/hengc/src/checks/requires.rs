//! requires 前提检查：E404 前提不可满足、W104 前提冗余，
//! 并复用 E501（类型不匹配）与 E503（未声明名称）。
//!
//! 见 `docs/design/overview.md` §3.3：精炼类型是**值域保证**，
//! 因此被类型蕴含的前提是冗余的，与类型矛盾的前提永不成立。

use std::collections::HashMap;

use crate::analysis::{classify, rule_param_intervals, type_interval, Verdict};
use crate::ast::{Operand, ProgramAst, RequireDecl, RuleDecl};
use crate::diagnostic::{codes, Diagnostic};

/// 检查所有 rule 的 `requires` 前提。
pub fn check_requires(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        let contract = match &rule.contract {
            Some(c) => c,
            None => continue,
        };
        let intervals = rule_param_intervals(rule, ast);

        for req in &contract.requires {
            let cmp = match &req.comparison {
                Some(c) => c,
                None => {
                    // 非简单比较：静态不可判定，但引用的名字仍要检查。
                    for op in operand_names(req) {
                        check_operand_known(&op, rule, ast, &req.text, req.line, diags);
                    }
                    continue;
                }
            };

            for op in [&cmp.lhs, &cmp.rhs] {
                if let Operand::Ident(name) = op {
                    check_operand_known(name, rule, ast, &req.text, req.line, diags);
                    check_numeric_operand(name, rule, ast, req.line, diags);
                }
            }

            match classify(cmp, &intervals) {
                Verdict::Satisfied => diags.push(Diagnostic::warn(
                    codes::W104_REQUIRES_REDUNDANT,
                    &rule.name,
                    req.line,
                    format!(
                        "requires({}) 已被参数类型的取值范围完全蕴含，是冗余前提；可删除，或改用更强的精炼类型约束",
                        req.text
                    ),
                )),
                Verdict::Unsatisfiable => diags.push(Diagnostic::error(
                    codes::E404_REQUIRES_UNSATISFIABLE,
                    &rule.name,
                    req.line,
                    format!(
                        "requires({}) 与参数类型的取值范围矛盾，该前提永不成立，规则无法被调用",
                        req.text
                    ),
                )),
                Verdict::Runtime => {}
            }
        }
    }
}

/// 收集一条前提中出现的全部标识符操作数（用于非简单比较的情形）。
fn operand_names(req: &RequireDecl) -> Vec<String> {
    // 非结构化前提只能从文本中粗略提取标识符。
    let mut out = Vec::new();
    let mut ident = String::new();
    for c in req.text.chars() {
        if c.is_alphanumeric() || c == '_' {
            ident.push(c);
        } else {
            if !ident.is_empty() {
                out.push(std::mem::take(&mut ident));
            }
        }
    }
    if !ident.is_empty() {
        out.push(ident);
    }
    out
}

/// 前提中引用的名字是否已知。
fn check_operand_known(
    name: &str,
    rule: &RuleDecl,
    ast: &ProgramAst,
    text: &str,
    line: usize,
    diags: &mut Vec<Diagnostic>,
) {
    let root = name.split('.').next().unwrap_or(name);
    let known_param = rule.params.iter().any(|p| p.name == root);
    let known_context = rule.context_bindings.iter().any(|c| c.name == root);
    let known_type = ast.types.iter().any(|t| t.name == root);
    if !known_param && !known_context && !known_type {
        diags.push(Diagnostic::error(
            codes::E503_UNDECLARED_NAME,
            &rule.name,
            line,
            format!("requires({}) 引用了未声明的名称 '{}'", text, root),
        ));
    }
}

/// 与数值类型比较才谈得上区间判定：非数值参数上的大小比较应报错。
fn check_numeric_operand(
    name: &str,
    rule: &RuleDecl,
    ast: &ProgramAst,
    line: usize,
    diags: &mut Vec<Diagnostic>,
) {
    let ty = match rule.params.iter().find(|p| p.name == name) {
        Some(p) => p.ty.clone(),
        None => return,
    };
    // 「已知但非数值」的类型才报错；完全未知的类型由 E503 负责，不重复报。
    if is_builtin_non_numeric(&ty) {
        diags.push(Diagnostic::error(
            codes::E501_TYPE_MISMATCH,
            &rule.name,
            line,
            format!("requires 中的 '{}' 是非数值类型，无法做大小比较", name),
        ));
    } else if type_interval(&ty, ast).is_none() && is_known_type(&ty, ast) {
        diags.push(Diagnostic::error(
            codes::E501_TYPE_MISMATCH,
            &rule.name,
            line,
            format!("requires 中的 '{}' 类型 '{}' 不支持大小比较", name, ty),
        ));
    }
}

/// 类型名是否已知（已声明的类型或别名）。
fn is_known_type(ty: &str, ast: &ProgramAst) -> bool {
    ast.types.iter().any(|t| t.name == ty)
}

/// 类型是否是「已知但非数值」的内置类型。
fn is_builtin_non_numeric(ty: &str) -> bool {
    matches!(ty, "String" | "Bool" | "Bytes" | "Timestamp" | "Duration")
}

/// 收集每个 rule 需要在运行时断言的前提（M2 由后端插入断言）。
pub fn collect_runtime_requires(ast: &ProgramAst) -> HashMap<String, Vec<RequireDecl>> {
    let mut out: HashMap<String, Vec<RequireDecl>> = HashMap::new();
    for rule in &ast.rules {
        let contract = match &rule.contract {
            Some(c) => c,
            None => continue,
        };
        let intervals = rule_param_intervals(rule, ast);
        let mut runtime = Vec::new();
        for req in &contract.requires {
            let verdict = match &req.comparison {
                Some(cmp) => classify(cmp, &intervals),
                None => Verdict::Runtime,
            };
            if verdict == Verdict::Runtime {
                runtime.push(req.clone());
            }
        }
        if !runtime.is_empty() {
            out.insert(rule.name.clone(), runtime);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_unsatisfiable_requires_e404() {
        let src = r#"
        type Qty = Int(min: 0);
        rule A(qty: Qty) {
          contract { requires(qty <= -1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::E404_REQUIRES_UNSATISFIABLE));
    }

    #[test]
    fn detects_redundant_requires_w104() {
        let src = r#"
        type Qty = Int(min: 1);
        rule A(qty: Qty) {
          contract { requires(qty >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::W104_REQUIRES_REDUNDANT));
    }

    #[test]
    fn runtime_requires_produces_no_diagnostic() {
        let src = r#"
        type Qty = Int(min: 0);
        rule A(qty: Qty) {
          contract { requires(qty >= 5); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(
            !diags
                .iter()
                .any(|d| d.code == codes::E404_REQUIRES_UNSATISFIABLE
                    || d.code == codes::W104_REQUIRES_REDUNDANT),
            "得到 {:?}",
            diags
        );
    }

    #[test]
    fn comparison_on_non_numeric_type_is_e501() {
        let src = r#"
        rule A(name: String) {
          contract { requires(name >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E501_TYPE_MISMATCH));
    }

    #[test]
    fn requires_referencing_unknown_name_is_e503() {
        let src = r#"
        rule A(qty: Qty) {
          contract { requires(unknown_thing >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn unknown_param_type_is_reported_once() {
        let src = r#"
        rule A(u: Unknown) {
          contract { requires(u >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        let e503 = diags
            .iter()
            .filter(|d| d.code == codes::E503_UNDECLARED_NAME)
            .count();
        assert_eq!(e503, 1, "未声明类型应只报一次 E503，得到 {:?}", diags);
    }

    #[test]
    fn runtime_requires_are_collected_for_backend() {
        let src = r#"
        type Qty = Int(min: 0);
        rule A(qty: Qty) {
          contract { requires(qty >= 5); }
          impl @ai {}
        }
        "#;
        let ast = crate::checks::parse_for_test(src);
        let runtime = super::collect_runtime_requires(&ast);
        assert_eq!(runtime.get("A").map(|v| v.len()), Some(1));
    }

    #[test]
    fn satisfied_requires_are_not_collected_for_runtime() {
        let src = r#"
        type Qty = Int(min: 1);
        rule A(qty: Qty) {
          contract { requires(qty >= 1); }
          impl @ai {}
        }
        "#;
        let ast = crate::checks::parse_for_test(src);
        let runtime = super::collect_runtime_requires(&ast);
        assert!(!runtime.contains_key("A"));
    }
}
