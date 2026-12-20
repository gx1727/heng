//! 健壮性回归：任何输入都不得让检查器 panic。
//!
//! 这些用例对应计划的 Review Focus 第 1 条：畸形输入必须被安全跳过或安全终止，
//! 绝不允许 panic 或死循环。

use hengc::checks::check_source;

fn assert_no_panic(src: &str) {
    let _ = check_source(src);
}

#[test]
fn empty_and_whitespace_only() {
    assert_no_panic("");
    assert_no_panic("   \n\t  ");
    assert_no_panic("\n\n\n");
}

#[test]
fn unterminated_constructs() {
    assert_no_panic("rule A( {");
    assert_no_panic("rule A() { impl @ai { transaction {");
    assert_no_panic("rule A() { contract { ensures(");
    assert_no_panic("type");
    assert_no_panic("type X =");
    assert_no_panic("schema {");
    assert_no_panic("schema { Sku {");
    assert_no_panic("state S {");
    assert_no_panic("state S { transitions {");
}

#[test]
fn unterminated_string_and_comment() {
    assert_no_panic("rule A() { intent { \"未闭合字符串");
    assert_no_panic("/* 未闭合块注释\nrule A() {}");
    assert_no_panic("rule A() {} // 行注释到文件尾");
}

#[test]
fn stray_punctuation() {
    assert_no_panic("}}}}}}");
    assert_no_panic("))))");
    assert_no_panic(",,,,;");
    assert_no_panic("@#$%^&");
    assert_no_panic("rule");
    assert_no_panic("rule ()");
    assert_no_panic("rule A");
    assert_no_panic("impl @ai {");
}

#[test]
fn deeply_nested_blocks() {
    let mut src = String::from("rule A() { impl @ai {");
    for _ in 0..200 {
        src.push_str(" { ");
    }
    src.push_str(" db.Sku.set_x(id: id); ");
    for _ in 0..200 {
        src.push_str(" } ");
    }
    src.push_str(" } }");
    assert_no_panic(&src);
}

#[test]
fn very_long_single_line() {
    let mut src = String::from("rule A() { impl @ai {");
    for _ in 0..5000 {
        src.push_str(" db.Sku.set_x(id: id); ");
    }
    src.push_str(" } }");
    assert_no_panic(&src);
}

#[test]
fn chinese_identifiers_and_comments() {
    assert_no_panic("rule 规则名(参数: 类型) { impl @ai { } }");
    assert_no_panic("// 中文注释\n/* 中文块注释 */\nrule A() {}");
}

#[test]
fn null_bytes_and_control_chars() {
    assert_no_panic("rule A() {\u{0} impl @ai {} }");
    assert_no_panic("\u{1}\u{2}\u{3}");
}
