//! 增量检查的缓存。
//!
//! 缓存内容：每个源文件的内容哈希 + 它的文件内诊断 + 程序事实。
//! 缓存损坏时直接忽略（退化为全量重算），绝不 panic。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity};
use crate::facts::ProgramFacts;

/// 缓存格式版本。**修改检查逻辑或诊断文案时请 +1** —— 缓存按文件内容哈希命中，
/// 不感知检查器的变更，必须靠版本号整体失效。
pub const CACHE_VERSION: u32 = 3;

const CACHE_MAGIC: &[u8; 4] = b"HGC2";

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

/// 读缓存（二进制）；损坏或版本不符时返回空缓存。
pub fn load(dir: &Path) -> CacheFile {
    let path = dir.join("cache.hgc");
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => return CacheFile::default(),
    };
    decode_cache(&bytes).unwrap_or_default()
}

/// 写缓存（二进制；失败不致命，只影响性能）。
pub fn save(dir: &Path, cache: &CacheFile) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("cache.hgc"), encode_cache(cache)).map_err(|e| e.to_string())
}

// ---------- 二进制缓存文件编解码 ----------

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_str(buf: &mut Vec<u8>, s: &str) {
    put_u32(buf, s.len() as u32);
    buf.extend_from_slice(s.as_bytes());
}

struct Cur<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cur<'a> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn u32(&mut self) -> Option<u32> {
        let b: [u8; 4] = self.buf.get(self.pos..self.pos + 4)?.try_into().ok()?;
        self.pos += 4;
        Some(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> Option<u64> {
        let b: [u8; 8] = self.buf.get(self.pos..self.pos + 8)?.try_into().ok()?;
        self.pos += 8;
        Some(u64::from_le_bytes(b))
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let bytes = self.buf.get(self.pos..self.pos + len)?;
        self.pos += len;
        String::from_utf8(bytes.to_vec()).ok()
    }
}

/// 编码整个缓存文件。
pub fn encode_cache(cache: &CacheFile) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(CACHE_MAGIC);
    put_u32(&mut buf, CACHE_VERSION);
    put_u32(&mut buf, cache.files.len() as u32);
    for (path, cf) in &cache.files {
        put_str(&mut buf, path);
        put_u64(&mut buf, cf.hash);
        put_u32(&mut buf, cf.diagnostics.len() as u32);
        for d in &cf.diagnostics {
            put_str(&mut buf, &d.code);
            buf.push(match d.severity {
                Severity::Error => 0,
                Severity::Warn => 1,
            });
            put_str(&mut buf, &d.rule);
            put_u32(&mut buf, d.line as u32);
            put_str(&mut buf, &d.message);
        }
        let facts = crate::cache_codec::encode(&cf.facts);
        put_u32(&mut buf, facts.len() as u32);
        buf.extend_from_slice(&facts);
    }
    buf
}

/// 解码整个缓存文件；畸形或版本不符返回 `None`。
pub fn decode_cache(bytes: &[u8]) -> Option<CacheFile> {
    if bytes.len() < 8 || &bytes[..4] != CACHE_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if version != CACHE_VERSION {
        return None;
    }
    let mut c = Cur { buf: bytes, pos: 8 };
    let n = c.u32()? as usize;
    let mut files = HashMap::new();
    for _ in 0..n {
        let path = c.str()?;
        let hash = c.u64()?;
        let dn = c.u32()? as usize;
        let mut diagnostics = Vec::new();
        for _ in 0..dn {
            let code = c.str()?;
            let sev = c.u8()?;
            let rule = c.str()?;
            let line = c.u32()? as usize;
            let message = c.str()?;
            diagnostics.push(CachedDiagnostic {
                code,
                severity: if sev == 0 {
                    Severity::Error
                } else {
                    Severity::Warn
                },
                rule,
                line,
                message,
            });
        }
        let flen = c.u32()? as usize;
        let fbytes = c.buf.get(c.pos..c.pos + flen)?;
        c.pos += flen;
        let facts = crate::cache_codec::decode(fbytes)?;
        files.insert(
            path,
            CachedFile {
                hash,
                diagnostics,
                facts,
            },
        );
    }
    Some(CacheFile {
        version: CACHE_VERSION,
        files,
    })
}
