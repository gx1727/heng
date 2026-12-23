use hengc::hir::build_hir;
use hengc::lexer::Lexer;
use hengc::parser::Parser;

fn hir(src: &str) -> hengc::hir::HirProgram {
    build_hir(&Parser::new(Lexer::new(src).tokenize()).parse_program())
}

#[test]
fn parses_service_with_routes_and_bindings() {
    let h = hir(r#"
        rule PlaceOrder(id: Id<Order>, qty: Int) { impl @ai {} }
        service Orders {
          route POST /orders -> PlaceOrder as Receipt {
            path id: Id<Order>;
            body qty: Int;
            error OutOfStock -> 409;
          }
        }
    "#);
    assert_eq!(h.services.len(), 1);
    assert_eq!(h.services[0].name, "Orders");
    assert_eq!(h.services[0].routes.len(), 1);
    let r = &h.services[0].routes[0];
    assert_eq!(r.method, "POST");
    assert_eq!(r.path, "/orders");
    assert_eq!(r.rule, "PlaceOrder");
    assert_eq!(r.response.as_deref(), Some("Receipt"));
    assert_eq!(r.bindings.len(), 2);
    assert_eq!(r.errors[0].variant, "OutOfStock");
    assert_eq!(r.errors[0].status, 409);
}

#[test]
fn extracts_path_placeholders_in_order() {
    let h =
        hir("rule R(a: Int, b: Int) { impl @ai {} } service S { route GET /x/{a}/y/{b} -> R; }");
    assert_eq!(
        h.services[0].routes[0].path_params,
        vec!["a".to_string(), "b".to_string()]
    );
}

#[test]
fn service_without_block_yields_no_services() {
    assert!(hir("type Q = Int(min: 1);").services.is_empty());
}
