use std::collections::HashSet;
use std::path::Path;

use hengc::diagnostic::ALL_CODES;

fn spec_text() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/spec-v0.1.md");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读取 {} 失败: {}", p.display(), e))
}

#[test]
fn spec_diagnostic_table_matches_code_registry() {
    let text = spec_text();
    let mut in_doc: HashSet<String> = HashSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        for cell in trimmed.split('|') {
            let cell = cell.trim().trim_matches('`').trim_matches('*').trim();
            if (cell.starts_with('E') || cell.starts_with('W'))
                && cell
                    .chars()
                    .nth(1)
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
                && cell.contains('_')
            {
                in_doc.insert(cell.to_string());
            }
        }
    }
    let in_code: HashSet<String> = ALL_CODES.iter().map(|c| c.to_string()).collect();
    let missing_in_doc: Vec<&String> = in_code.difference(&in_doc).collect();
    let missing_in_code: Vec<&String> = in_doc.difference(&in_code).collect();
    assert!(
        missing_in_doc.is_empty(),
        "代码中存在但规范未记录: {:?}",
        missing_in_doc
    );
    assert!(
        missing_in_code.is_empty(),
        "规范中存在但代码未实现: {:?}",
        missing_in_code
    );
}
