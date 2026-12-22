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
    std::fs::write(dir.join("cache.json"), "{ 这不是 JSON").unwrap();
    let c = load(&dir);
    assert!(c.files.is_empty());
}
