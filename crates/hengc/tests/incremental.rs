//! 增量校验的不变式与性能测试。
//!
//! 核心不变式：**增量结果必须与全量结果逐条相同**。

use std::path::{Path, PathBuf};

use hengc::checks::{check_files, check_files_with_stats};

fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

fn key(d: &hengc::diagnostic::Diagnostic) -> String {
    format!("{}|{}|{}|{}", d.code, d.line, d.rule, d.message)
}

fn sorted(diags: &[hengc::diagnostic::Diagnostic]) -> Vec<String> {
    let mut v: Vec<String> = diags.iter().map(key).collect();
    v.sort();
    v
}

#[test]
fn incremental_equals_full_for_multi_file_program() {
    let dir = std::env::temp_dir().join("hengc-incr-multi");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files = vec![
        write_file(
            &dir,
            "types.heng",
            "type Q = Int(min: 1);\ntype Id = Int;\n",
        ),
        write_file(
            &dir,
            "state.heng",
            "state S { A; B; transitions { A -> B; } }\n",
        ),
        write_file(
            &dir,
            "rule1.heng",
            "rule R1(q: Q) { contract { requires(q >= 1); } effects { write(db.Sku, by: q); } impl @ai {} }\n",
        ),
        write_file(
            &dir,
            "rule2.heng",
            "rule R2() { impl @ai { transition(cur, S.B, expected_version: v); } }\n",
        ),
    ];

    let full = check_files(&files, None);
    let mut cache = hengc::cache::CacheFile::default();
    let first = check_files(&files, Some(&mut cache));
    let second = check_files(&files, Some(&mut cache));

    let f = sorted(&full);
    assert_eq!(f, sorted(&first), "首次（有缓存写入）与全量不一致");
    assert_eq!(f, sorted(&second), "二次（全命中）与全量不一致");
}

#[test]
fn editing_one_file_keeps_results_correct() {
    let dir = std::env::temp_dir().join("hengc-incr-edit");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = write_file(&dir, "a.heng", "rule A() { impl @ai {} }\n");
    let b = write_file(&dir, "b.heng", "rule B() { impl @ai {} }\n");
    let mut cache = hengc::cache::CacheFile::default();
    check_files(&[a.clone(), b.clone()], Some(&mut cache));
    // 给 a 加一个非法跃迁（状态声明在 b 里 → 跨文件）
    write_file(
        &dir,
        "a.heng",
        "rule A() { impl @ai { transition(cur, S.Nope, expected_version: v); } }\n",
    );
    write_file(
        &dir,
        "b.heng",
        "state S { A; B; transitions { A -> B; } }\nrule B() { impl @ai {} }\n",
    );
    let inc = check_files(&[a.clone(), b.clone()], Some(&mut cache));
    let full = check_files(&[a.clone(), b.clone()], None);
    let i = sorted(&inc);
    assert_eq!(i, sorted(&full), "增量与全量不一致");
    assert!(
        i.iter().any(|k| k.contains("E101")),
        "应报出非法跃迁: {:?}",
        i
    );
}

#[test]
fn unchanged_files_are_not_reparsed() {
    let dir = std::env::temp_dir().join("hengc-incr-hits");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for i in 0..5 {
        files.push(write_file(
            &dir,
            &format!("f{}.heng", i),
            &format!("rule R{}() {{ impl @ai {{}} }}\n", i),
        ));
    }
    let mut cache = hengc::cache::CacheFile::default();
    let (_, first) = check_files_with_stats(&files, Some(&mut cache));
    assert_eq!(first.computed, 5);
    assert_eq!(first.hit, 0);
    let (_, second) = check_files_with_stats(&files, Some(&mut cache));
    assert_eq!(second.hit, 5, "第二次应全部命中缓存");
    assert_eq!(second.computed, 0, "第二次不应重新解析");
}

#[test]
fn cached_run_is_not_slower_than_full() {
    let dir = std::env::temp_dir().join("hengc-incr-speed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for i in 0..40 {
        files.push(write_file(
            &dir,
            &format!("f{}.heng", i),
            &format!(
                "type T{} = Int(min: 1);\nrule R{}(q: T{}) {{ contract {{ requires(q >= 1); }} impl @ai {{}} }}\n",
                i, i, i
            ),
        ));
    }
    let mut cache = hengc::cache::CacheFile::default();
    let t0 = std::time::Instant::now();
    check_files(&files, Some(&mut cache));
    let cold = t0.elapsed();
    let t1 = std::time::Instant::now();
    check_files(&files, Some(&mut cache));
    let warm = t1.elapsed();
    assert!(
        warm <= cold,
        "缓存命中应不慢于全量: cold={:?} warm={:?}",
        cold,
        warm
    );
}

#[test]
fn cache_survives_across_processes() {
    // 缓存写到磁盘，第二次（模拟新进程）应能命中。
    let dir = std::env::temp_dir().join("hengc-incr-persist");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = write_file(&dir, "a.heng", "rule A() { impl @ai {} }\n");
    let cache_dir = dir.join("cache");
    let mut cache = hengc::cache::CacheFile::default();
    check_files(std::slice::from_ref(&f), Some(&mut cache));
    hengc::cache::save(&cache_dir, &cache).unwrap();
    // 重新加载缓存（模拟新进程）
    let mut loaded = hengc::cache::load(&cache_dir);
    let (_, stats) = check_files_with_stats(std::slice::from_ref(&f), Some(&mut loaded));
    assert_eq!(stats.hit, 1, "跨进程应命中缓存");
    assert_eq!(stats.computed, 0);
}
