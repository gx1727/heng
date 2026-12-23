//! 工程模型：解析 `heng.toml`。
//!
//! `heng.toml` 是 Heng 的一等工程清单：源文件、存储后端、入口形态、服务配置都写在这里。
//! 本模块**不引入任何依赖**——用最小的 TOML 子集解析器实现（只支持段、键值、字符串/整数/布尔/字符串数组）。

use std::path::{Path, PathBuf};

/// 生成程序的入口形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryMode {
    /// 有 `service` 块就启动 HTTP 服务，否则退回演示入口。
    Auto,
    /// 始终使用演示入口（`print_api()` + `run_demo()`）。
    Demo,
    /// 使用用户手写的 `custom_main.rs`（逃生舱：手写代码不受契约保护）。
    Custom,
}

impl EntryMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            EntryMode::Auto => "auto",
            EntryMode::Demo => "demo",
            EntryMode::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<EntryMode> {
        match s {
            "auto" => Some(EntryMode::Auto),
            "demo" => Some(EntryMode::Demo),
            "custom" => Some(EntryMode::Custom),
            _ => None,
        }
    }
}

/// `[service]` 段。
#[derive(Debug, Clone)]
pub struct ServiceConfig {
    pub host: String,
    pub port: u16,
    /// 可选的钩子文件（相对工程根目录）；存在时生成代码会调用它。
    pub middleware: Option<PathBuf>,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        ServiceConfig {
            host: "127.0.0.1".to_string(),
            port: 8080,
            middleware: None,
        }
    }
}

/// 一个 Heng 工程。
#[derive(Debug, Clone)]
pub struct Project {
    /// `heng.toml` 所在目录（相对路径以此为基准）。
    pub root: PathBuf,
    /// `heng.toml` 自身路径。
    pub path: PathBuf,
    pub name: String,
    /// `memory` | `sqlite` | `postgres`。
    pub db: String,
    pub entry: EntryMode,
    /// 源文件（绝对路径，保持声明顺序）。
    pub files: Vec<PathBuf>,
    pub service: ServiceConfig,
}

/// 工程配置错误（带行号，便于诊断输出）。
#[derive(Debug, Clone)]
pub struct ProjectError {
    pub line: usize,
    pub message: String,
}

impl ProjectError {
    fn new(line: usize, message: impl Into<String>) -> ProjectError {
        ProjectError {
            line,
            message: message.into(),
        }
    }
}

/// 解析 TOML 值。
#[derive(Debug, Clone)]
enum RawValue {
    Str(String),
    Int(i64),
    /// 布尔值：解析器支持，但当前没有布尔型配置项，因此取值暂未使用。
    #[allow(dead_code)]
    Bool(bool),
    Array(Vec<String>),
}

impl RawValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            RawValue::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_int(&self) -> Option<i64> {
        match self {
            RawValue::Int(n) => Some(*n),
            _ => None,
        }
    }
}

/// 取一个配置段。
fn section<'a>(sections: &'a [(String, RawSection)], name: &str) -> Option<&'a RawSection> {
    sections.iter().find(|(n, _)| n == name).map(|(_, s)| s)
}

/// 一个配置段：`[project]` 等。
#[derive(Debug, Clone, Default)]
struct RawSection {
    line: usize,
    entries: Vec<(String, RawValue, usize)>,
}

impl RawSection {
    fn get(&self, key: &str) -> Option<&RawValue> {
        self.entries
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, v, _)| v)
    }

    fn line_of(&self, key: &str) -> usize {
        self.entries
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, _, l)| *l)
            .unwrap_or(self.line)
    }
}

/// 读入并解析 `heng.toml`。
pub fn load_project(path: &Path) -> Result<Project, ProjectError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| ProjectError::new(0, format!("读取 {} 失败: {}", path.display(), e)))?;
    let sections = parse_toml(&text)?;
    let root = path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    // 段名必须在白名单内。
    for (name, _) in sections.iter() {
        match name.as_str() {
            "project" | "service" | "sources" => {}
            other => {
                let line = sections
                    .iter()
                    .find(|(n, _)| n == other)
                    .map(|(_, s)| s.line)
                    .unwrap_or(0);
                return Err(ProjectError::new(line, format!("未知配置段 '[{}]'", other)));
            }
        }
    }

    // [project]
    let project = section(&sections, "project")
        .ok_or_else(|| ProjectError::new(1, "缺少配置项 'name'（段 [project] 缺失）"))?;
    let mut name: Option<String> = None;
    let mut db = "memory".to_string();
    let mut entry = EntryMode::Auto;
    for (key, value, line) in &project.entries {
        match key.as_str() {
            "name" => {
                let v = value
                    .as_str()
                    .ok_or_else(|| ProjectError::new(*line, "配置项 'name' 需要字符串值"))?;
                name = Some(v.to_string());
            }
            "db" => {
                let v = value
                    .as_str()
                    .ok_or_else(|| ProjectError::new(*line, "配置项 'db' 需要字符串值"))?;
                if !matches!(v, "memory" | "sqlite" | "postgres") {
                    return Err(ProjectError::new(
                        *line,
                        format!("未知存储后端 '{}'（支持 memory / sqlite / postgres）", v),
                    ));
                }
                db = v.to_string();
            }
            "entry" => {
                let v = value
                    .as_str()
                    .ok_or_else(|| ProjectError::new(*line, "配置项 'entry' 需要字符串值"))?;
                entry = EntryMode::parse(v).ok_or_else(|| {
                    ProjectError::new(
                        *line,
                        format!("未知入口模式 '{}'（支持 auto / demo / custom）", v),
                    )
                })?;
            }
            other => return Err(ProjectError::new(*line, format!("未知配置项 '{}'", other))),
        }
    }
    let name = name.ok_or_else(|| ProjectError::new(1, "缺少配置项 'name'"))?;

    // [service]
    let mut service = ServiceConfig::default();
    if let Some(section) = section(&sections, "service") {
        for (key, value, line) in &section.entries {
            match key.as_str() {
                "host" => {
                    let v = value
                        .as_str()
                        .ok_or_else(|| ProjectError::new(*line, "配置项 'host' 需要字符串值"))?;
                    service.host = v.to_string();
                }
                "port" => {
                    let v = value
                        .as_int()
                        .ok_or_else(|| ProjectError::new(*line, "配置项 'port' 需要整数"))?;
                    if !(0..=65535).contains(&v) {
                        return Err(ProjectError::new(
                            *line,
                            format!("端口 {} 超出范围（0-65535）", v),
                        ));
                    }
                    service.port = v as u16;
                }
                "middleware" => {
                    let v = value.as_str().ok_or_else(|| {
                        ProjectError::new(*line, "配置项 'middleware' 需要字符串值")
                    })?;
                    service.middleware = Some(root.join(v));
                }
                other => return Err(ProjectError::new(*line, format!("未知配置项 '{}'", other))),
            }
        }
    }

    // [sources]
    let sources = section(&sections, "sources")
        .ok_or_else(|| ProjectError::new(1, "缺少配置项 'files'（段 [sources] 缺失）"))?;
    let raw_files = match sources.get("files") {
        Some(RawValue::Array(items)) => items.clone(),
        Some(_) => {
            return Err(ProjectError::new(
                sources.line_of("files"),
                "配置项 'files' 需要字符串数组",
            ))
        }
        None => return Err(ProjectError::new(sources.line, "缺少配置项 'files'")),
    };
    let mut files = Vec::new();
    for rel in raw_files {
        let full = root.join(&rel);
        if !full.exists() {
            return Err(ProjectError::new(
                sources.line_of("files"),
                format!("源文件不存在: {}", rel),
            ));
        }
        files.push(full);
    }

    Ok(Project {
        root,
        path: path.to_path_buf(),
        name,
        db,
        entry,
        files,
        service,
    })
}

/// 从 `start` 逐级向上查找 `heng.toml`（最多 5 层）。
pub fn discover_project(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start.to_path_buf());
    for _ in 0..5 {
        let d = dir?;
        let candidate = d.join("heng.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent().map(|p| p.to_path_buf());
    }
    None
}

/// 迷你 TOML 解析：返回「段名 → 段内容」。
fn parse_toml(text: &str) -> Result<Vec<(String, RawSection)>, ProjectError> {
    let mut sections: Vec<(String, RawSection)> = Vec::new();
    let mut current: Option<String> = None;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(ProjectError::new(line_no, "配置段写法应为 '[名字]'"));
            }
            let name = line[1..line.len() - 1].trim().to_string();
            if name.is_empty() {
                return Err(ProjectError::new(line_no, "配置段名不能为空"));
            }
            if !sections.iter().any(|(n, _)| *n == name) {
                sections.push((
                    name.clone(),
                    RawSection {
                        line: line_no,
                        entries: Vec::new(),
                    },
                ));
            }
            current = Some(name);
            continue;
        }
        let (key, value_text) = match line.split_once('=') {
            Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
            None => {
                return Err(ProjectError::new(
                    line_no,
                    format!("无法解析的配置行: {}", line),
                ))
            }
        };
        if key.is_empty() {
            return Err(ProjectError::new(line_no, "配置项名不能为空"));
        }
        let value = parse_value(&value_text, line_no)?;
        let section_name = match &current {
            Some(s) => s.clone(),
            None => {
                return Err(ProjectError::new(
                    line_no,
                    format!("配置项 '{}' 必须写在某个段内", key),
                ))
            }
        };
        if let Some((_, section)) = sections.iter_mut().find(|(n, _)| *n == section_name) {
            section.entries.push((key, value, line_no));
        }
    }
    Ok(sections)
}

/// 解析一个 TOML 值。
fn parse_value(text: &str, line: usize) -> Result<RawValue, ProjectError> {
    if text.is_empty() {
        return Err(ProjectError::new(line, "配置项缺少取值"));
    }
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest
            .find('"')
            .ok_or_else(|| ProjectError::new(line, "字符串没有闭合的双引号"))?;
        return Ok(RawValue::Str(rest[..end].to_string()));
    }
    if text.starts_with('[') {
        let end = text
            .find(']')
            .ok_or_else(|| ProjectError::new(line, "数组没有闭合的方括号"))?;
        let inner = &text[1..end];
        let mut items = Vec::new();
        for part in inner.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let s = p
                .strip_prefix('"')
                .and_then(|r| r.find('"').map(|i| r[..i].to_string()));
            match s {
                Some(s) => items.push(s),
                None => {
                    return Err(ProjectError::new(
                        line,
                        format!("数组元素需要双引号字符串: {}", p),
                    ))
                }
            }
        }
        return Ok(RawValue::Array(items));
    }
    // 裸值：先去掉行尾注释。
    let bare = match text.find(" #") {
        Some(i) => text[..i].trim(),
        None => text.trim(),
    };
    match bare {
        "true" => Ok(RawValue::Bool(true)),
        "false" => Ok(RawValue::Bool(false)),
        other => {
            if let Ok(n) = other.parse::<i64>() {
                Ok(RawValue::Int(n))
            } else {
                Ok(RawValue::Str(other.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, content: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("hengc-project-unit");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, content).unwrap();
        p
    }

    /// 一个带 [sources] 的最小工程（源文件必须真实存在）。
    fn write_project(name: &str, content: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("hengc-project-unit");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.heng"), "type Quantity = Int(min: 1);\n").unwrap();
        write(name, content)
    }

    #[test]
    fn parses_minimal_project() {
        let p = write_project(
            "min.heng.toml",
            "[project]\nname = \"demo\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
        );
        let proj = load_project(&p).unwrap();
        assert_eq!(proj.name, "demo");
        assert_eq!(proj.db, "memory");
        assert_eq!(proj.entry, EntryMode::Auto);
        assert_eq!(proj.service.host, "127.0.0.1");
        assert_eq!(proj.service.port, 8080);
        assert_eq!(proj.files.len(), 1);
        assert!(proj.files[0].ends_with("src/a.heng"));
    }

    #[test]
    fn rejects_unknown_key() {
        let p = write_project(
            "unknown.heng.toml",
            "[project]\nname = \"x\"\nnope = 1\n\n[sources]\nfiles = [\"src/a.heng\"]\n",
        );
        let err = load_project(&p).unwrap_err();
        assert!(err.message.contains("未知配置项 'nope'"), "{}", err.message);
        assert_eq!(err.line, 3);
    }

    #[test]
    fn rejects_unknown_section() {
        let p = write_project(
            "sect.heng.toml",
            "[project]\nname = \"x\"\n\n[sources]\nfiles = [\"src/a.heng\"]\n\n[other]\na = 1\n",
        );
        let err = load_project(&p).unwrap_err();
        assert!(
            err.message.contains("未知配置段 '[other]'"),
            "{}",
            err.message
        );
    }

    #[test]
    fn requires_files() {
        let p = write("nofiles.heng.toml", "[project]\nname = \"x\"\n");
        let err = load_project(&p).unwrap_err();
        assert!(err.message.contains("files"), "{}", err.message);
    }

    #[test]
    fn rejects_missing_source_file() {
        let dir = std::env::temp_dir().join("hengc-project-unit");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("miss.heng.toml");
        std::fs::write(
            &p,
            "[project]\nname = \"x\"\n\n[sources]\nfiles = [\"src/none.heng\"]\n",
        )
        .unwrap();
        let err = load_project(&p).unwrap_err();
        assert!(err.message.contains("源文件不存在"), "{}", err.message);
    }

    #[test]
    fn entry_mode_round_trips() {
        for m in [EntryMode::Auto, EntryMode::Demo, EntryMode::Custom] {
            assert_eq!(EntryMode::parse(m.as_str()), Some(m));
        }
        assert_eq!(EntryMode::parse("nope"), None);
    }
}
