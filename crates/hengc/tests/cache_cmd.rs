use hengc::cache::{hash_content, load, save, CacheFile};

#[test]
fn hash_is_stable_and_content_sensitive() {
    assert_eq!(hash_content("abc"), hash_content("abc"));
    assert_ne!(hash_content("abc"), hash_content("abd"));
}

#[test]
fn cache_roundtrip() {
    let dir = std::env::temp_dir().join("hengc-cache-test");
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = CacheFile::default();
    c.files.insert(
        "/tmp/a.heng".to_string(),
        hengc::cache::CachedFile {
            hash: 42,
            diagnostics: vec![],
            facts: Default::default(),
        },
    );
    save(&dir, &c).unwrap();
    let back = load(&dir);
    assert!(back.files.contains_key("/tmp/a.heng"));
    assert_eq!(back.files["/tmp/a.heng"].hash, 42);
}

#[test]
fn corrupted_cache_is_ignored() {
    let dir = std::env::temp_dir().join("hengc-cache-corrupt");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("cache.hgc"), b"garbage").unwrap();
    let c = load(&dir);
    assert!(c.files.is_empty());
}

use hengc::checks::check_files;
use std::path::PathBuf;

fn write_file(dir: &std::path::Path, name: &str, content: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

fn diag_key(d: &hengc::diagnostic::Diagnostic) -> String {
    format!("{}|{}|{}|{}", d.code, d.line, d.rule, d.message)
}

#[test]
fn incremental_result_matches_full_check() {
    let dir = std::env::temp_dir().join("hengc-incr-equal");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = write_file(
        &dir,
        "a.heng",
        "type Q = Int(min: 1);\nrule A(q: Q) { contract { requires(q >= 1); } impl @ai {} }\n",
    );
    let b = write_file(
        &dir,
        "b.heng",
        "rule B() { impl @ai { transition(cur, S.X, expected_version: v); } }\n",
    );

    let full = check_files(&[a.clone(), b.clone()], None);
    let mut cache = hengc::cache::CacheFile::default();
    let _ = check_files(&[a.clone(), b.clone()], Some(&mut cache));
    let inc = check_files(&[a.clone(), b.clone()], Some(&mut cache));

    let mut f: Vec<String> = full.iter().map(diag_key).collect();
    let mut i: Vec<String> = inc.iter().map(diag_key).collect();
    f.sort();
    i.sort();
    assert_eq!(f, i);
}

#[test]
fn binary_cache_is_smaller_than_json() {
    let ast = hengc::parser::Parser::new(
        hengc::lexer::Lexer::new(
            "type Q = Int(min: 1);\nrule R(q: Q) { contract { requires(q >= 1); } impl @ai {} }",
        )
        .tokenize(),
    )
    .parse_program();
    let f = hengc::facts::facts_of(&ast);
    let bin = hengc::cache_codec::encode(&f);
    let js = serde_json::to_vec(&f).unwrap();
    assert!(
        bin.len() < js.len(),
        "二进制应比 JSON 小: bin={} js={}",
        bin.len(),
        js.len()
    );
}

#[test]
fn cache_with_old_version_is_discarded() {
    let dir = std::env::temp_dir().join("hengc-cache-ver");
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = CacheFile::default();
    c.files.insert(
        "/tmp/a.heng".to_string(),
        hengc::cache::CachedFile {
            hash: 7,
            diagnostics: vec![],
            facts: Default::default(),
        },
    );
    save(&dir, &c).unwrap();
    // 篡改版本号（检查器/文案变更时靠版本号整体失效）
    let mut bytes = std::fs::read(dir.join("cache.hgc")).unwrap();
    bytes[4] = 0;
    std::fs::write(dir.join("cache.hgc"), bytes).unwrap();
    assert!(load(&dir).files.is_empty());
}
