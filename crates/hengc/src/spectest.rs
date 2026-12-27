//! Spec-to-Test：从契约生成边界用例。
//!
//! v0.1 只生成**确定性**边界用例（不用 proptest），覆盖：
//! - 参数的边界取值；
//! - requires 的越界取值（应 panic）；
//! - 状态跃迁的合法/非法用例。

use crate::hir::{HirProgram, HirRule, HirTypeKind};

/// 列出全部契约标记（覆盖率报告用它与测试产物比对）。
///
/// 标记形如 `requires qty >= 1` / `transition ReservationStatus.Reserved`，
/// 与生成测试里的 `// hengc-contract: <标记>` 一一对应。
pub fn contract_marks(hir: &HirProgram) -> Vec<String> {
    let mut out = Vec::new();
    for r in &hir.rules {
        for req in &r.contract.requires {
            out.push(format!("requires {}", req.text));
        }
        for t in crate::checks::extract::collect_transition_calls(&r.body) {
            out.push(format!("transition {}", t.target_state));
        }
    }
    out
}

/// 只生成**未覆盖**的契约测试（按覆盖率缺口补测）。
///
/// `covered` 是从已有测试文件里提取到的契约标记（`coverage::covered_marks`）。
pub fn generate_tests_for_missing(
    hir: &HirProgram,
    covered: &std::collections::HashSet<String>,
) -> String {
    let mut out = String::new();
    out.push_str("// 由 hengc spec test --fill 自动生成（只补未覆盖的契约）。\n");
    out.push_str("use heng_app::app::*;\n\n");
    out.push_str(
        "fn make_backend() -> std::sync::Arc<std::sync::Mutex<dyn heng_app::runtime::Backend>> {\n",
    );
    out.push_str(
        "    std::sync::Arc::new(std::sync::Mutex::new(heng_app::runtime::MemoryBackend::new(heng_app::app::schema())))\n        as std::sync::Arc<std::sync::Mutex<dyn heng_app::runtime::Backend>>\n}\n\n",
    );

    for r in &hir.rules {
        let fn_name = snake(&r.name);
        // requires 缺口
        for (req_idx, req) in r.contract.requires.iter().enumerate() {
            if covered.contains(&format!("requires {}", req.text)) {
                continue;
            }
            let cmp = match &req.comparison {
                Some(c) => c,
                None => continue,
            };
            let (name, c) = match (&cmp.lhs, &cmp.rhs) {
                (crate::ast::Operand::Ident(n), crate::ast::Operand::Literal(c)) => (n.clone(), *c),
                _ => continue,
            };
            let param = match r.params.iter().find(|p| p.name == name) {
                Some(p) => p,
                None => continue,
            };
            let bad = match cmp.op {
                crate::ast::CmpOp::Ge => c - 1,
                crate::ast::CmpOp::Gt => c,
                crate::ast::CmpOp::Le => c + 1,
                crate::ast::CmpOp::Lt => c,
                _ => continue,
            };
            let mut args: Vec<(String, String)> = r
                .params
                .iter()
                .map(|q| (q.name.clone(), default_value(hir, &q.ty)))
                .collect();
            if let Some(slot) = args.iter_mut().find(|(n, _)| *n == param.name) {
                slot.1 = bad.to_string();
            }
            let arg_list: Vec<String> = args.iter().map(|(_, v)| v.clone()).collect();
            out.push_str(&format!("// hengc-contract: requires {}\n", req.text));
            out.push_str(&format!(
                "#[test]\n#[should_panic(expected = \"契约被违反\")]\nfn {}_requires_fill_{}_{}() {{\n",
                fn_name,
                name,
                req_idx
            ));
            out.push_str("    let backend = make_backend();\n");
            out.push_str("    let mut app = heng_app::app::App::new(backend);\n");
            for seed in seed_statements(hir, r) {
                out.push_str(&seed);
            }
            out.push_str(&format!(
                "    let mut ctx = heng_app::app::{}Ctx::new(&mut app);\n",
                pascal(&fn_name)
            ));
            out.push_str(&format!(
                "    let _ = heng_app::app::{}(&mut ctx{});\n",
                fn_name,
                if arg_list.is_empty() {
                    String::new()
                } else {
                    format!(", {}", arg_list.join(", "))
                }
            ));
            out.push_str("}\n\n");
        }

        // 跃迁缺口
        for st in &hir.states {
            for (from, to) in &st.transitions {
                let mark = format!("transition {}.{}", st.name, to);
                if covered.contains(&mark) {
                    continue;
                }
                out.push_str(&format!("// hengc-contract: {}\n", mark));
                out.push_str(&format!(
                    "#[test]\nfn {}_transition_fill_{}_{}_{}() {{\n",
                    fn_name,
                    st.name.to_lowercase(),
                    from.to_lowercase(),
                    to.to_lowercase()
                ));
                out.push_str("    let backend = make_backend();\n");
                out.push_str("    let mut app = heng_app::app::App::new(backend);\n");
                for seed in seed_statements(hir, r) {
                    out.push_str(&seed);
                }
                out.push_str(&format!(
                    "    let mut ctx = heng_app::app::{}Ctx::new(&mut app);\n",
                    pascal(&fn_name)
                ));
                out.push_str(&format!(
                    "    let _ = ctx.transition_{}({}::{}, {}::{}, None);\n",
                    snake(&st.name),
                    st.name,
                    from,
                    st.name,
                    to
                ));
                out.push_str("}\n\n");
            }
        }
    }
    out
}

/// 生成测试文件内容（不含属性测试）。
pub fn generate_spec_tests(hir: &HirProgram) -> String {
    generate_spec_tests_inner(hir, false)
}

/// 生成测试文件内容（含属性测试，需要 `proptest` 依赖）。
pub fn generate_spec_tests_with_props(hir: &HirProgram) -> String {
    generate_spec_tests_inner(hir, true)
}

/// 生成测试文件内容。`with_props` 为真时额外生成属性测试。
pub fn generate_spec_tests_inner(hir: &HirProgram, with_props: bool) -> String {
    let mut out = String::new();
    out.push_str("// 由 hengc spec test 自动生成，请勿手工修改。\n");
    out.push_str("use heng_app::app::*;\n\n");
    out.push_str(
        "fn make_backend() -> std::sync::Arc<std::sync::Mutex<dyn heng_app::runtime::Backend>> {\n",
    );
    out.push_str(
        "    std::sync::Arc::new(std::sync::Mutex::new(heng_app::runtime::MemoryBackend::new(heng_app::app::schema())))\n        as std::sync::Arc<std::sync::Mutex<dyn heng_app::runtime::Backend>>\n}\n\n",
    );
    for r in &hir.rules {
        out.push_str(&tests_for_rule(hir, r));
    }
    if with_props {
        for r in &hir.rules {
            out.push_str(&property_tests_for_rule(hir, r));
        }
    }
    out
}

/// 属性测试：对带 ensures 的 rule 做随机输入。
fn property_tests_for_rule(hir: &HirProgram, r: &HirRule) -> String {
    // 有数值参数才值得做随机输入。
    let has_numeric = r.params.iter().any(|p| {
        let base = p.ty.split('<').next().unwrap_or(&p.ty);
        is_numeric(hir, base)
    });
    if !has_numeric {
        return String::new();
    }
    let mut out = String::new();
    let fn_name = snake(&r.name);
    out.push_str(
        "#[cfg(feature = \"proptest\")]
",
    );
    out.push_str(
        "mod props {
",
    );
    out.push_str(
        "    use proptest::prelude::*;
",
    );
    out.push_str(
        "    use heng_app::app::*;

",
    );
    out.push_str(
        "    fn make_backend() -> std::sync::Arc<std::sync::Mutex<dyn heng_app::runtime::Backend>> {
",
    );
    out.push_str("        std::sync::Arc::new(std::sync::Mutex::new(heng_app::runtime::MemoryBackend::new(heng_app::app::schema())))
            as std::sync::Arc<std::sync::Mutex<dyn heng_app::runtime::Backend>>
    }

");
    out.push_str(
        "    proptest! {
",
    );
    out.push_str(&format!(
        "        #[test]
        fn {}_property(
",
        fn_name
    ));
    // 参数：数值参数用 proptest 范围生成。
    for p in &r.params {
        let base = p.ty.split('<').next().unwrap_or(&p.ty);
        if is_numeric(hir, base) {
            out.push_str(&format!(
                "            {} in 1i64..1000,
",
                p.name
            ));
        }
    }
    out.push_str(
        "        ) {
",
    );
    out.push_str(
        "            let backend = make_backend();
",
    );
    out.push_str(
        "            let mut app = heng_app::app::App::new(backend);
",
    );
    for seed in seed_statements(hir, r) {
        out.push_str(&seed);
    }
    out.push_str(&format!(
        "            let mut ctx = heng_app::app::{}Ctx::new(&mut app);
",
        pascal(&fn_name)
    ));
    let args: Vec<String> = r
        .params
        .iter()
        .map(|p| {
            let base = p.ty.split('<').next().unwrap_or(&p.ty);
            if is_numeric(hir, base) {
                format!("{} as i64", p.name)
            } else {
                default_value(hir, &p.ty)
            }
        })
        .collect();
    out.push_str(&format!(
        "            let _ = heng_app::app::{}(&mut ctx{});
",
        fn_name,
        if args.is_empty() {
            String::new()
        } else {
            format!(", {}", args.join(", "))
        }
    ));
    out.push_str(
        "        }
    }
}

",
    );
    out
}

/// 类型是否是数值（可做 proptest 随机生成）。
fn is_numeric(hir: &HirProgram, base: &str) -> bool {
    if matches!(base, "Int" | "UInt" | "Decimal") {
        return true;
    }
    hir.types
        .iter()
        .find(|t| t.name == base)
        .map(|t| !matches!(t.kind, HirTypeKind::Id { .. }))
        .unwrap_or(false)
}

/// 一个生成的测试用例：名字、实参列表、是否应 panic。
type SpecCase = (String, Vec<(String, String)>, bool);

/// 一条 rule 的测试。
fn tests_for_rule(hir: &HirProgram, r: &HirRule) -> String {
    let mut out = String::new();
    let fn_name = snake(&r.name);

    // ---- 参数边界用例 ----
    // （用例名, 实参列表, 是否应 panic）
    let mut cases: Vec<SpecCase> = Vec::new();
    // 每个参数各取几个代表性取值，其余参数用默认值。
    for (i, p) in r.params.iter().enumerate() {
        for (label, value) in param_values(hir, &p.ty) {
            // 违反 requires 的取值不用于正常用例（契约会正确地拦下它）。
            if let Some(n) = numeric_value(&value) {
                if r.contract.requires.iter().any(|req| {
                    req.comparison
                        .as_ref()
                        .map(|c| violates(c, &p.name, n))
                        .unwrap_or(false)
                }) {
                    continue;
                }
            }
            let mut args: Vec<(String, String)> = r
                .params
                .iter()
                .map(|q| (q.name.clone(), default_value(hir, &q.ty)))
                .collect();
            args[i] = (p.name.clone(), value);
            cases.push((
                format!("{}_case_{}_{}", fn_name, p.name, label),
                args,
                false,
            ));
        }
    }
    if cases.is_empty() {
        cases.push((format!("{}_no_args", fn_name), Vec::new(), false));
    }

    out.push_str(&format!("#[test]\nfn {}_boundary_params() {{\n", fn_name));
    for (name, args, _) in &cases {
        out.push_str(&format!("    // 用例 {}\n", name));
        out.push_str("    let backend = make_backend();\n");
        out.push_str("    let mut app = heng_app::app::App::new(backend);\n");
        // 播种：rule 读到的表要先有数据，否则契约检查会正确地拦下。
        for seed in seed_statements(hir, r) {
            out.push_str(&seed);
        }
        out.push_str(&format!(
            "    let mut ctx = heng_app::app::{}Ctx::new(&mut app);\n",
            pascal(&fn_name)
        ));
        // Rust 的位置实参没有名字。
        let arg_list: Vec<String> = args.iter().map(|(_, v)| v.clone()).collect();
        out.push_str(&format!(
            "    let _ = heng_app::app::{}(&mut ctx{});\n",
            fn_name,
            if arg_list.is_empty() {
                String::new()
            } else {
                format!(", {}", arg_list.join(", "))
            }
        ));
    }
    out.push_str("}\n\n");

    // ---- requires 越界用例（应 panic）：证明契约真的会拦住越界 ----
    for req in &r.contract.requires {
        let cmp = match &req.comparison {
            Some(c) => c,
            None => continue,
        };
        let (name, c) = match (&cmp.lhs, &cmp.rhs) {
            (crate::ast::Operand::Ident(n), crate::ast::Operand::Literal(c)) => (n.clone(), *c),
            _ => continue,
        };
        let param = match r.params.iter().find(|p| p.name == name) {
            Some(p) => p,
            None => continue,
        };
        // 构造一个违反前提的取值。
        let bad = match cmp.op {
            crate::ast::CmpOp::Ge => c - 1,
            crate::ast::CmpOp::Gt => c,
            crate::ast::CmpOp::Le => c + 1,
            crate::ast::CmpOp::Lt => c,
            _ => continue,
        };
        let mut args: Vec<(String, String)> = r
            .params
            .iter()
            .map(|q| (q.name.clone(), default_value(hir, &q.ty)))
            .collect();
        if let Some(slot) = args.iter_mut().find(|(n, _)| *n == param.name) {
            slot.1 = bad.to_string();
        }
        let arg_list: Vec<String> = args.iter().map(|(_, v)| v.clone()).collect();
        out.push_str(&format!("// hengc-contract: requires {}\n", req.text));
        out.push_str(&format!(
            "#[test]\n#[should_panic(expected = \"契约被违反\")]\nfn {}_requires_rejects_out_of_range() {{\n",
            fn_name
        ));
        out.push_str("    let backend = make_backend();\n");
        out.push_str("    let mut app = heng_app::app::App::new(backend);\n");
        for seed in seed_statements(hir, r) {
            out.push_str(&seed);
        }
        out.push_str(&format!(
            "    let mut ctx = heng_app::app::{}Ctx::new(&mut app);\n",
            pascal(&fn_name)
        ));
        out.push_str(&format!(
            "    let _ = heng_app::app::{}(&mut ctx{});\n",
            fn_name,
            if arg_list.is_empty() {
                String::new()
            } else {
                format!(", {}", arg_list.join(", "))
            }
        ));
        out.push_str("}\n\n");
    }

    // ---- 状态跃迁用例 ----
    for st in &hir.states {
        if st.transitions.is_empty() {
            continue;
        }
        out.push_str(&format!("#[test]\nfn {}_state_transitions() {{\n", fn_name));
        for (from, to) in &st.transitions {
            out.push_str(&format!(
                "// hengc-contract: transition {}.{}\n",
                st.name, to
            ));
            out.push_str(&format!("    // 合法跃迁 {} -> {}\n", from, to));
            out.push_str("    let backend = make_backend();\n");
            out.push_str("    let mut app = heng_app::app::App::new(backend);\n");
            for seed in seed_statements(hir, r) {
                out.push_str(&seed);
            }
            out.push_str(&format!(
                "    let mut ctx = heng_app::app::{}Ctx::new(&mut app);\n",
                pascal(&fn_name)
            ));
            out.push_str(&format!(
                "    let _ = ctx.transition_{}({}::{}, {}::{}, None);\n",
                snake(&st.name),
                st.name,
                from,
                st.name,
                to
            ));
        }
        out.push_str("}\n\n");
    }

    out
}

/// 生成播种语句：把 rule 读到的表各插入一行默认数据。
fn seed_statements(hir: &HirProgram, r: &HirRule) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for c in &r.context {
        let entity = match &c.entity {
            Some(e) => e.clone(),
            None => continue,
        };
        if seen.contains(&entity) {
            continue;
        }
        seen.push(entity.clone());
        let schema = match hir.schemas.iter().find(|s| s.entity == entity) {
            Some(s) => s,
            None => continue,
        };
        let fields: Vec<String> = schema
            .fields
            .iter()
            .map(|f| format!("{}: {}", f.name, default_value(hir, &f.ty)))
            .collect();
        out.push(format!(
            "    let _ = app.{}.insert(heng_app::app::{} {{ {} }});\n",
            snake(&entity),
            crate::codegen::schema_struct_name(&entity),
            fields.join(", ")
        ));
    }
    if !out.is_empty() {
        // 播种必须落库：Memory 后端的 undo 日志在 commit 后才清空，
        // 否则 rule 事务回滚会把未提交的种子一并撤销（与 demo seed 行为一致）。
        out.push(
            "    if let Err(e) = app.backend.lock().unwrap().commit() {\n        heng_app::runtime::transaction_backend_failed(\"spec seed\", \"commit\", e);\n    }\n"
                .to_string(),
        );
    }
    out
}

/// 取值是否为整数（用于判断是否违反 requires）。
fn numeric_value(value: &str) -> Option<i64> {
    value.trim().parse::<i64>().ok()
}

/// 取值是否违反某个 requires 前置条件。
fn violates(cmp: &crate::ast::Comparison, param: &str, value: i64) -> bool {
    let (name, c) = match (&cmp.lhs, &cmp.rhs) {
        (crate::ast::Operand::Ident(n), crate::ast::Operand::Literal(c)) => (n, *c),
        (crate::ast::Operand::Literal(c), crate::ast::Operand::Ident(n)) => (n, *c),
        _ => return false,
    };
    if name != param {
        return false;
    }
    match cmp.op {
        crate::ast::CmpOp::Ge => value < c,
        crate::ast::CmpOp::Gt => value <= c,
        crate::ast::CmpOp::Le => value > c,
        crate::ast::CmpOp::Lt => value >= c,
        crate::ast::CmpOp::Eq => value != c,
        crate::ast::CmpOp::Ne => value == c,
    }
}

/// 参数的代表性取值。
fn param_values(hir: &HirProgram, ty: &str) -> Vec<(String, String)> {
    let base = ty.split('<').next().unwrap_or(ty);
    // 领域 ID
    if let Some(t) = hir.types.iter().find(|t| t.name == base) {
        if matches!(t.kind, HirTypeKind::Id { .. }) {
            return vec![("min".to_string(), format!("{}::new(1)", base))];
        }
        // 精炼类型的边界
        if let HirTypeKind::Int { min, max } = &t.kind {
            let mut out = Vec::new();
            if let Some(m) = min {
                out.push(("min".to_string(), m.to_string()));
            }
            out.push(("zero".to_string(), "0".to_string()));
            if let Some(m) = max {
                out.push(("max".to_string(), m.to_string()));
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    match base {
        "Bool" => vec![
            ("true".to_string(), "true".to_string()),
            ("false".to_string(), "false".to_string()),
        ],
        "String" => vec![("sample".to_string(), "\"x\".to_string()".to_string())],
        _ => vec![("one".to_string(), "1".to_string())],
    }
}

/// 参数/字段的默认取值。
fn default_value(hir: &HirProgram, ty: &str) -> String {
    let base = ty.split('<').next().unwrap_or(ty);
    if let Some(t) = hir.types.iter().find(|t| t.name == base) {
        if matches!(t.kind, HirTypeKind::Id { .. }) {
            return format!("{}::new(1)", base);
        }
        return "1".to_string();
    }
    // 状态/枚举：取第一个变体。
    if let Some(st) = hir.states.iter().find(|s| s.name == base) {
        return match st.variants.first() {
            Some(v) => format!("{}::{}", base, v),
            None => "0".to_string(),
        };
    }
    if let Some(e) = hir.enums.iter().find(|e| e.name == base) {
        return match e.variants.first() {
            Some(v) => format!("{}::{}", base, v),
            None => "0".to_string(),
        };
    }
    match base {
        "Bool" => "true".to_string(),
        "String" => "\"x\".to_string()".to_string(),
        _ => "1".to_string(),
    }
}

/// 蛇形命名。
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// 帕斯卡命名。
fn pascal(name: &str) -> String {
    name.split('_')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut cs = s.chars();
            match cs.next() {
                Some(c) => c.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn hir(src: &str) -> HirProgram {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        crate::hir::build_hir(&ast)
    }

    #[test]
    fn missing_tests_only_cover_uncovered_marks() {
        let h = hir("type Qty = Int(min: 0);
             rule R(q: Qty) { contract { requires(q >= 1); } impl @ai {} }");
        let mut covered = std::collections::HashSet::new();
        covered.insert("requires q >= 1".to_string());
        let code = generate_tests_for_missing(&h, &covered);
        assert!(!code.contains("requires_fill"), "{}", code);
    }

    #[test]
    fn missing_tests_generated_when_uncovered() {
        let h = hir("type Qty = Int(min: 0);
             rule R(q: Qty) { contract { requires(q >= 1); } impl @ai {} }");
        let code = generate_tests_for_missing(&h, &std::collections::HashSet::new());
        assert!(
            code.contains("// hengc-contract: requires q >= 1"),
            "{}",
            code
        );
        assert!(code.contains("requires_fill"), "{}", code);
    }

    #[test]
    fn missing_transition_tests_generated() {
        let h = hir("state S { A; B; transitions { A -> B; } }
             rule R() { impl @ai { transition(cur, S.B, expected_version: v); } }");
        let code = generate_tests_for_missing(&h, &std::collections::HashSet::new());
        assert!(
            code.contains("// hengc-contract: transition S.B"),
            "{}",
            code
        );
        assert!(code.contains("transition_fill"), "{}", code);
    }

    #[test]
    fn generated_transition_tests_carry_marks() {
        let h = hir("state S { A; B; transitions { A -> B; } }
             rule R() { impl @ai { transition(cur, S.B, expected_version: v); } }");
        let code = generate_spec_tests(&h);
        assert!(
            code.contains("// hengc-contract: transition S.B"),
            "{}",
            code
        );
    }

    #[test]
    fn generates_test_for_each_rule() {
        let h = hir("type Qty = Int; rule R(qty: Qty) { impl @ai { } }");
        let code = generate_spec_tests(&h);
        assert!(code.contains("#[test]"), "{}", code);
        assert!(code.contains("fn r_boundary_params"), "{}", code);
    }

    #[test]
    fn generates_state_transition_tests() {
        let h = hir("state S { A; B; transitions { A -> B; } } rule R() { impl @ai { } }");
        let code = generate_spec_tests(&h);
        assert!(code.contains("fn r_state_transitions"), "{}", code);
        assert!(code.contains("S::A"), "{}", code);
    }

    #[test]
    fn property_tests_are_optional() {
        let h = hir("type Qty = Int; rule R(qty: Qty) { impl @ai { } }");
        assert!(!generate_spec_tests(&h).contains("proptest!"));
        assert!(generate_spec_tests_with_props(&h).contains("proptest!"));
    }

    #[test]
    fn generates_boundary_values_for_refined_types() {
        let h = hir("type Qty = Int(min: 1, max: 9); rule R(qty: Qty) { impl @ai { } }");
        let code = generate_spec_tests(&h);
        // 实参是位置参数（Rust 没有具名实参）。
        assert!(code.contains("&mut ctx, 1)"), "{}", code);
        assert!(code.contains("&mut ctx, 9)"), "{}", code);
    }
}
