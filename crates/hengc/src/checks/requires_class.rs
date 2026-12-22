//! requires 前提检查（跨文件）：E404 前提不可满足、W104 前提冗余，
//! 并复用 E503（未声明名称）。
//!
//! 只看程序事实，因此增量检查时不需要 AST。

use std::collections::HashMap;

use crate::analysis::{classify, Interval, Verdict};
use crate::ast::Operand;
use crate::diagnostic::{codes, Diagnostic};
use crate::facts::{interval_of, ProgramFacts};

/// 检查所有 rule 的 `requires` 前提。
pub fn check_requires(facts: &ProgramFacts, diags: &mut Vec<Diagnostic>) {
    for rule in &facts.rules {
        // 参数的取值区间（跨文件：类型可能声明在别的文件）。
        let mut intervals: HashMap<String, Interval> = HashMap::new();
        for p in &rule.params {
            if let Some((min, max)) = interval_of(facts, &p.ty) {
                intervals.insert(p.name.clone(), Interval { min, max });
            }
        }

        for (text, line, cmp) in &rule.requires {
            let cmp = match cmp {
                Some(c) => c,
                None => {
                    // 非简单比较：静态不可判定，但引用的名字仍要检查。
                    for op in operand_names(text) {
                        check_operand_known(&op, rule, facts, text, *line, diags);
                    }
                    continue;
                }
            };

            for op in [&cmp.lhs, &cmp.rhs] {
                if let Operand::Ident(name) = op {
                    check_operand_known(name, rule, facts, text, *line, diags);
                }
            }

            match classify(cmp, &intervals) {
                Verdict::Satisfied => diags.push(Diagnostic::warn(
                    codes::W104_REQUIRES_REDUNDANT,
                    &rule.name,
                    *line,
                    format!(
                        "requires({}) 已被参数类型的取值范围完全蕴含，是冗余前提；可删除，或改用更强的精炼类型约束",
                        text
                    ),
                )),
                Verdict::Unsatisfiable => diags.push(Diagnostic::error(
                    codes::E404_REQUIRES_UNSATISFIABLE,
                    &rule.name,
                    *line,
                    format!(
                        "requires({}) 与参数类型的取值范围矛盾，该前提永不成立，规则无法被调用",
                        text
                    ),
                )),
                Verdict::Runtime => {}
            }
        }
    }
}

/// 前提引用的名字是否已知：参数、context 绑定或已声明的类型。
fn check_operand_known(
    name: &str,
    rule: &crate::facts::RuleFact,
    facts: &ProgramFacts,
    text: &str,
    line: usize,
    diags: &mut Vec<Diagnostic>,
) {
    let root = name.split('.').next().unwrap_or(name);
    let known_param = rule.params.iter().any(|p| p.name == root);
    let known_context = rule.context.iter().any(|c| c == root);
    let known_type = facts.types.iter().any(|t| t.name == root);
    if !known_param && !known_context && !known_type {
        diags.push(Diagnostic::error(
            codes::E503_UNDECLARED_NAME,
            &rule.name,
            line,
            format!("requires({}) 引用了未声明的名称 '{}'", text, root),
        ));
    }
}

/// 从前提文本里粗略提取标识符（非简单比较时用）。
fn operand_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut ident = String::new();
    for c in text.chars() {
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
