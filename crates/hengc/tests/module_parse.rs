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
