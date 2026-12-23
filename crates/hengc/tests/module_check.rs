use hengc::checks::modules::{check_modules, ModuleUnit};
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn unit(name: &str, src: &str) -> ModuleUnit {
    let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
    ModuleUnit {
        name: name.to_string(),
        imports: ast.imports.iter().map(|i| i.name.clone()).collect(),
        ast,
    }
}

fn codes(units: &[ModuleUnit]) -> Vec<String> {
    check_modules(units)
        .into_iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn missing_import_is_e803() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit("rules", "rule R(q: Qty) { impl @ai { return Ok(q); } }"),
    ]);
    assert!(c.contains(&"E803_MISSING_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn importing_pub_decl_is_clean() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models;\nrule R(q: Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn private_decl_is_e802() {
    let c = codes(&[
        unit("models", "type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models;\nrule R(q: Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn unknown_module_is_e801() {
    let c = codes(&[unit("rules", "import nowhere;\nrule R() { impl @ai {} }")]);
    assert!(c.contains(&"E801_UNKNOWN_MODULE".to_string()), "{:?}", c);
}

#[test]
fn duplicate_module_stem_is_e805() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit("models", "pub type Other = Int;"),
    ]);
    assert!(c.contains(&"E805_DUPLICATE_MODULE".to_string()), "{:?}", c);
}

#[test]
fn importing_same_module_twice_is_e805() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit(
            "rules",
            "import models;\nimport models;\nrule R() { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E805_DUPLICATE_MODULE".to_string()), "{:?}", c);
}

#[test]
fn two_imported_modules_exporting_same_name_is_e804() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit("b", "pub type Qty = Int;"),
        unit(
            "use",
            "import a;\nimport b;\nrule R(q: Qty) { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E804_IMPORT_CONFLICT".to_string()), "{:?}", c);
}

#[test]
fn imported_name_clashing_with_local_is_e804() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit(
            "use",
            "import a;\ntype Qty = Int;\nrule R(q: Qty) { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E804_IMPORT_CONFLICT".to_string()), "{:?}", c);
}

#[test]
fn unused_import_is_w120() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit("rules", "import models;\nrule R() { impl @ai {} }"),
    ]);
    assert!(c.contains(&"W120_UNUSED_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn private_type_only_used_in_let_annotation_is_e802() {
    // Review Focus #1
    let c = codes(&[
        unit("models", "type Hidden = Int;"),
        unit(
            "use",
            "import models;\nrule R() { impl { let x: Hidden = 1; return Ok(x); } }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn private_schema_entity_in_id_is_e802() {
    // Review Focus #3
    let c = codes(&[
        unit("models", "schema { Sku { id: Int; } }"),
        unit("use", "import models;\ntype SkuId = Id<Sku>;"),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn service_referencing_rule_needs_import_and_pub() {
    // Review Focus #4
    let c = codes(&[
        unit(
            "rules",
            "rule R(): Result<Int, E> { impl @ai { return Ok(1); } }",
        ),
        unit("svc", "import rules;\nservice S { route GET /a -> R; }"),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
    let ok = codes(&[
        unit(
            "rules",
            "pub rule R(): Result<Int, E> { impl @ai { return Ok(1); } }",
        ),
        unit("svc", "import rules;\nservice S { route GET /a -> R; }"),
    ]);
    assert!(ok.is_empty(), "{:?}", ok);
}

#[test]
fn local_use_of_private_decl_needs_no_pub() {
    let c = codes(&[unit(
        "m",
        "type Qty = Int(min: 1);\nrule R(q: Qty) { impl @ai { return Ok(q); } }",
    )]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn parameter_named_like_a_type_is_not_a_reference() {
    // Review Focus #2：局部变量（小写）不参与全局名比对
    let c = codes(&[unit(
        "m",
        "pub type Qty = Int(min: 1);\nrule R(qty: Int) { impl @ai { let qty = qty + 1; return Ok(qty); } }",
    )]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn single_file_local_decls_are_clean() {
    let dir = std::env::temp_dir().join("hengc-module-single");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.heng");
    std::fs::write(&p, "type Qty = Int(min: 1);\n").unwrap();
    assert!(hengc::checks::modules::check_module_files(&[p]).is_empty());
}

#[test]
fn cross_file_reference_without_pub_or_import_is_reported() {
    // 直接强制：哪怕一个 pub/import 都没写，跨文件引用也要报错。
    let dir = std::env::temp_dir().join("hengc-module-no-syntax");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("models.heng");
    let b = dir.join("rules.heng");
    std::fs::write(&a, "type Qty = Int(min: 1);\n").unwrap();
    std::fs::write(&b, "rule R(q: Qty) { impl @ai { return Ok(q); } }\n").unwrap();
    let codes: Vec<String> = hengc::checks::modules::check_module_files(&[a, b])
        .into_iter()
        .map(|d| d.code.to_string())
        .collect();
    assert!(
        codes
            .iter()
            .any(|c| c == "E802_PRIVATE_ACCESS" || c == "E803_MISSING_IMPORT"),
        "{:?}",
        codes
    );
}

#[test]
fn cli_check_and_build_block_on_missing_import() {
    use std::process::Command;
    let dir = std::env::temp_dir().join("hengc-module-cli");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("heng.toml"),
        "[project]\nname = \"modcli\"\nentry = \"demo\"\n\n[sources]\nfiles = [\"src/models.heng\", \"src/rules.heng\"]\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/models.heng"), "pub type Qty = Int(min: 1);\n").unwrap();
    std::fs::write(
        dir.join("src/rules.heng"),
        "rule R(q: Qty): Result<Int, E> { impl @ai { return Ok(q); } }\n",
    )
    .unwrap();

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let check = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .current_dir(&root)
        .args([
            "check",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&check.stdout);
    assert!(stdout.contains("E803_MISSING_IMPORT"), "{}", stdout);

    let build = Command::new(env!("CARGO_BIN_EXE_hengc"))
        .current_dir(&root)
        .args([
            "build",
            "--project",
            dir.join("heng.toml").to_str().unwrap(),
            "--out",
            dir.join("out").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(build.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&build.stdout);
    assert!(stdout.contains("E803_MISSING_IMPORT"), "{}", stdout);
}

#[test]
fn alias_import_qualified_access_is_clean() {
    let c = codes(&[
        unit(
            "models",
            "pub type Qty = Int(min: 1); pub enum E { A; } pub function D(q: Qty): Qty { impl { return q; } }",
        ),
        unit(
            "rules",
            "import models as m;\nrule R(q: m.Qty): Result<m.Qty, m.E> { impl { let x = m.D(q); return Ok(x); } }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn alias_import_does_not_bring_unqualified_names() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models as m;\nrule R(q: Qty) { impl @ai { let x = m.Qty; return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E803_MISSING_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn unknown_qualifier_is_e806() {
    let c = codes(&[
        unit("models", "pub type Qty = Int(min: 1);"),
        unit("rules", "rule R(q: z.Qty) { impl @ai { return Ok(q); } }"),
    ]);
    assert!(c.contains(&"E806_UNKNOWN_QUALIFIER".to_string()), "{:?}", c);
}

#[test]
fn qualified_private_is_e802() {
    let c = codes(&[
        unit("models", "type Qty = Int(min: 1);"),
        unit(
            "rules",
            "import models as m;\nrule R(q: m.Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.contains(&"E802_PRIVATE_ACCESS".to_string()), "{:?}", c);
}

#[test]
fn qualified_access_disambiguates_two_modules() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit("b", "pub type Qty = Int;"),
        unit(
            "use",
            "import a as ma;\nimport b as mb;\nrule R(q: ma.Qty, r: mb.Qty) { impl @ai { return Ok(q); } }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn alias_conflict_is_e805() {
    let c = codes(&[
        unit("a", "pub type Qty = Int;"),
        unit("b", "pub type Other = Int;"),
        unit(
            "use",
            "import a as x;\nimport b as x;\nrule R() { impl @ai {} }",
        ),
    ]);
    assert!(c.contains(&"E805_DUPLICATE_MODULE".to_string()), "{:?}", c);
}

#[test]
fn alias_used_in_service_route_is_clean() {
    let c = codes(&[
        unit(
            "rules",
            "pub rule R(): Result<Int, E> { impl @ai { return Ok(1); } }",
        ),
        unit(
            "svc",
            "import rules as r;\nservice S { route GET /a -> r.R; }",
        ),
    ]);
    assert!(c.is_empty(), "{:?}", c);
}

#[test]
fn qualified_usage_counts_for_w120() {
    let c = codes(&[
        unit("models", "pub type Qty = Int;"),
        unit(
            "rules",
            "import models as m;\nrule R(q: m.Qty) { impl @ai {} }",
        ),
    ]);
    assert!(!c.contains(&"W120_UNUSED_IMPORT".to_string()), "{:?}", c);
}

#[test]
fn field_access_prefix_is_not_a_qualifier() {
    let c = codes(&[unit(
        "m",
        "type SkuId = Id<Sku>;\nschema { Sku { id: SkuId; available_qty: Int; } }\nrule R(s: Sku): Result<Int, E> { impl { let q = s.available_qty; return Ok(q); } }",
    )]);
    assert!(c.is_empty(), "{:?}", c);
}
