use hengc::cache_codec::{decode, encode};

fn facts_of(src: &str) -> hengc::facts::ProgramFacts {
    let ast = hengc::parser::Parser::new(hengc::lexer::Lexer::new(src).tokenize()).parse_program();
    hengc::facts::facts_of(&ast)
}

#[test]
fn encode_decode_roundtrip() {
    let f = facts_of(
        "type Qty = Int(min: 1, max: 9);
         state S { A; B; transitions { A -> B; } }
         schema { Sku { id: Int; qty: Qty; } }
         rule R(q: Qty) {
           context { sku_before = db.Sku.get(q); }
           contract { requires(q >= 1); }
           impl @ai { transition(cur, S.B, expected_version: v); }
         }",
    );
    let bytes = encode(&f);
    let back = decode(&bytes).expect("应能解码");
    assert_eq!(back, f);
}

#[test]
fn decode_rejects_bad_magic() {
    assert!(decode(b"XXXX").is_none());
    assert!(decode(b"").is_none());
}

#[test]
fn decode_rejects_truncated_input() {
    let f = facts_of("type Q = Int;");
    let bytes = encode(&f);
    assert!(decode(&bytes[..bytes.len() - 1]).is_none());
}

#[test]
fn decode_rejects_wrong_version() {
    let mut bytes = encode(&facts_of("type Q = Int;"));
    bytes[4] = 99;
    assert!(decode(&bytes).is_none());
}
