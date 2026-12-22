//! 增量检查的缓存。
//!
//! 缓存内容：每个源文件的内容哈希 + 它的文件内诊断 + 程序事实。
//! 缓存损坏时直接忽略（退化为全量重算），绝不 panic。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity};
use crate::facts::ProgramFacts;

pub const CACHE_VERSION: u32 = 1;

/// FNV-1a 64 位哈希（不引入依赖）。
pub fn hash_content(content: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in content.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

/// 缓存目录：`~/.cache/hengc/<项目路径哈希>/`。
pub fn cache_dir(project: &Path) -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|_| PathBuf::from("/tmp"));
    let key = hash_content(&project.to_string_lossy());
    base.join("hengc").join(format!("{:016x}", key))
}

/// 缓存文件。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheFile {
    pub version: u32,
    pub files: HashMap<String, CachedFile>,
}

impl Default for CacheFile {
    fn default() -> Self {
        CacheFile {
            version: CACHE_VERSION,
            files: HashMap::new(),
        }
    }
}

/// 缓存的一个源文件条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFile {
    /// 内容哈希。
    pub hash: u64,
    /// 文件内诊断。
    pub diagnostics: Vec<CachedDiagnostic>,
    /// 程序事实。
    pub facts: ProgramFacts,
}

/// 缓存里的诊断（`Diagnostic.code` 是 `&'static str`，不能直接反序列化）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedDiagnostic {
    pub code: String,
    pub severity: Severity,
    pub rule: String,
    pub line: usize,
    pub message: String,
}

impl From<&Diagnostic> for CachedDiagnostic {
    fn from(d: &Diagnostic) -> Self {
        CachedDiagnostic {
            code: d.code.to_string(),
            severity: d.severity,
            rule: d.rule.clone(),
            line: d.line,
            message: d.message.clone(),
        }
    }
}

/// 便于把缓存条目还原成诊断。
pub trait DiagnosticExt {
    fn to_diagnostic(&self) -> Diagnostic;
}

impl DiagnosticExt for CachedDiagnostic {
    fn to_diagnostic(&self) -> Diagnostic {
        Diagnostic::from(self)
    }
}

impl From<&CachedDiagnostic> for Diagnostic {
    fn from(d: &CachedDiagnostic) -> Self {
        Diagnostic {
            code: leak_code(&d.code),
            severity: d.severity,
            rule: d.rule.clone(),
            line: d.line,
            message: d.message.clone(),
        }
    }
}

/// 诊断码在缓存里是字符串；还原时需要 `&'static str`。
/// 诊断码数量有限（十几条），泄漏一次即可。
fn leak_code(code: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static REGISTRY: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let reg = REGISTRY.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = reg.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.get(code) {
        return existing;
    }
    let leaked: &'static str = Box::leak(code.to_string().into_boxed_str());
    guard.insert(leaked);
    leaked
}

/// 读缓存；损坏或版本不符时返回空缓存。
pub fn load(dir: &Path) -> CacheFile {
    let path = dir.join("cache.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return CacheFile::default(),
    };
    match serde_json::from_str::<CacheFile>(&text) {
        Ok(c) if c.version == CACHE_VERSION => c,
        _ => CacheFile::default(),
    }
}

/// 写缓存（失败不致命，只影响性能）。
pub fn save(dir: &Path, cache: &CacheFile) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(cache).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("cache.json"), text).map_err(|e| e.to_string())
}
