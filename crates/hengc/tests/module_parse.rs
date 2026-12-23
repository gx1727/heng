use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn ast(src: &str) -> hengc::ast::ProgramAst {
    Parser::new(Lexer::new(src).tokenize()).parse_program()
}

#[test]
fn parses_pub_prefix_on_all_decl_kinds() {
    let a = ast(r#"
        pub type Qty = Int(min: 1);
        pub enum E { A; }
        pub state S { X; Y; transitions { X -> Y; } }
        pub schema { Sku { id: Int; } }
        pub rule R(): Result<Int, E> { impl { return Ok(1); } }
        pub function F(): Int { impl { return 1; } }
        "#);
    assert!(a.types[0].is_pub);
    assert!(a.enums[0].is_pub);
    assert!(a.states[0].is_pub);
    assert!(a.schemas[0].is_pub);
    assert!(a.rules[0].is_pub);
    assert!(a.functions[0].is_pub);
}

#[test]
fn declarations_are_private_by_default() {
    let a = ast("type Qty = Int(min: 1);\nenum E { A; }\n");
    assert!(!a.types[0].is_pub);
    assert!(!a.enums[0].is_pub);
}

#[test]
fn parses_import_statements() {
    let a = ast("import models;\nimport rules;\ntype Qty = Int(min: 1);\n");
    assert_eq!(a.imports.len(), 2);
    assert_eq!(a.imports[0].name, "models");
    assert_eq!(a.imports[1].name, "rules");
    assert_eq!(a.types.len(), 1);
}

#[test]
fn malformed_import_does_not_hang_or_panic() {
    let a = ast("import ;\ntype Qty = Int;\n");
    assert_eq!(a.types.len(), 1);
}

#[test]
fn parses_import_alias() {
    let a = ast("import models as m;\ntype Q = Int;\n");
    assert_eq!(a.imports.len(), 1);
    assert_eq!(a.imports[0].name, "models");
    assert_eq!(a.imports[0].alias.as_deref(), Some("m"));
    let b = ast("import models;\n");
    assert_eq!(b.imports[0].alias, None);
}

#[test]
fn qualified_type_text_is_kept_whole() {
    let a = ast(r#"
        pub type Money = Int;
        pub schema { Sku { id: Int; } }
        function F(q: m.Qty, r: Option<m.Qty>): Result<m.Money, m.Err> {
          impl { let x: m.Qty = q; return Ok(x); }
        }
        "#);
    let f = &a.functions[0];
    assert_eq!(f.params[0].ty, "m.Qty");
    assert_eq!(f.params[1].ty, "Option<m.Qty>");
    assert_eq!(f.return_type.as_deref(), Some("Result<m.Money, m.Err>"));
}

#[test]
fn qualified_type_in_id_and_service_binding() {
    let a =
        ast("type SkuId = Id<m.Sku>;\nservice S { route GET /x -> m.Rule { path id: m.SkuId; } }");
    assert_eq!(a.types.len(), 1);
    let b = a.services[0].routes[0].bindings[0].clone();
    assert_eq!(b.ty, "m.SkuId");
}

#[test]
fn qualified_route_rule_is_kept() {
    let a = ast("service S { route GET /x -> m.Rule; }");
    assert_eq!(a.services[0].routes[0].rule, "m.Rule");
}
