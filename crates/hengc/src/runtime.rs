//! Heng 运行时：类型化表、存储后端与契约断言辅助。
//!
//! 本模块**自包含**（只用 std），并被 `include_str!` 复制进生成的 cargo 项目，
//! 因此默认构建零外部依赖。
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;

/// 单元格值。
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Text(String),
    Bool(bool),
    Null,
}

impl Value {
    pub fn as_int(&self) -> i64 {
        match self {
            Value::Int(v) => *v,
            Value::Bool(b) => *b as i64,
            _ => 0,
        }
    }
    pub fn as_text(&self) -> String {
        match self {
            Value::Text(s) => s.clone(),
            Value::Int(v) => v.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => String::new(),
        }
    }
}

/// 实体：表的行类型必须能给出自己的键与版本。
pub trait Entity: Clone {
    /// 主键（i64）。
    fn key(&self) -> i64;
    /// 行版本（乐观锁）；默认 0。
    fn version(&self) -> i64 {
        0
    }
}

/// 数据库错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    NotFound,
    Conflict,
    Invariant(&'static str),
    Backend(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NotFound => write!(f, "记录不存在"),
            DbError::Conflict => write!(f, "并发冲突：版本不匹配"),
            DbError::Invariant(m) => write!(f, "不变量被违反: {}", m),
            DbError::Backend(m) => write!(f, "存储后端错误: {}", m),
        }
    }
}

impl std::error::Error for DbError {}

/// 后端事务控制失败：没有可靠的业务错误映射时立即失败，并保留阶段与原始错误。
pub fn transaction_backend_failed(rule: &str, stage: &str, error: DbError) -> ! {
    panic!("rule {} transaction {} failed: {}", rule, stage, error)
}

/// 回滚也失败时同时保留原业务错误与后端错误，不用其中一个覆盖另一个。
pub fn transaction_rollback_failed<E: fmt::Debug>(
    rule: &str,
    business_error: E,
    rollback_error: DbError,
) -> ! {
    panic!(
        "rule {} transaction business error {:?}; rollback failed: {}",
        rule, business_error, rollback_error
    )
}

/// 失败分支契约所需的实际状态读取失败：无法验证返回前状态时立即失败，不得静默放过。
pub fn contract_snapshot_failed(rule: &str, error: DbError) -> ! {
    panic!("rule {} ensures snapshot read failed: {}", rule, error)
}

/// 表结构描述。
#[derive(Debug, Clone)]
pub struct TableSchema {
    pub name: String,
    pub columns: Vec<ColumnSchema>,
    /// 版本列下标（乐观锁用）。
    pub version_col: Option<usize>,
}

/// 列的类型（SQLite 忽略它，PostgreSQL 用它建真列）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnTy {
    BigInt,
    Text,
    Bool,
}

/// 一列。
#[derive(Debug, Clone)]
pub struct ColumnSchema {
    pub name: String,
    pub ty: ColumnTy,
}

/// 整个库的表结构。
#[derive(Debug, Clone, Default)]
pub struct Schema {
    pub tables: Vec<TableSchema>,
}

/// 存储后端。
pub trait Backend: Send {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError>;
    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError>;
    fn update(
        &self,
        table: &str,
        key: i64,
        expected_version: Option<i64>,
        values: Vec<Value>,
    ) -> Result<(), DbError>;
    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError>;
    fn begin(&self) -> Result<(), DbError>;
    fn commit(&self) -> Result<(), DbError>;
    fn rollback(&self) -> Result<(), DbError>;
}

/// 内存后端：行存放在内存里，事务用 undo 日志实现。
pub struct MemoryBackend {
    schema: Schema,
    tables: RefCell<HashMap<String, Vec<Vec<Value>>>>,
    undo: RefCell<Vec<Undo>>,
}

enum Undo {
    Insert {
        table: String,
        index: usize,
    },
    Update {
        table: String,
        index: usize,
        old: Vec<Value>,
    },
}

impl MemoryBackend {
    pub fn new(schema: Schema) -> Self {
        let mut tables = HashMap::new();
        for t in &schema.tables {
            tables.insert(t.name.clone(), Vec::new());
        }
        MemoryBackend {
            schema,
            tables: RefCell::new(tables),
            undo: RefCell::new(Vec::new()),
        }
    }

    fn version_col(&self, table: &str) -> Option<usize> {
        self.schema
            .tables
            .iter()
            .find(|t| t.name == table)
            .and_then(|t| t.version_col)
    }

    fn find_index(&self, table: &str, key: i64) -> Option<usize> {
        let tables = self.tables.borrow();
        let rows = tables.get(table)?;
        rows.iter()
            .position(|r| r.first().map(|v| v.as_int()) == Some(key))
    }

    fn current_version(&self, table: &str, index: usize) -> i64 {
        match self.version_col(table) {
            Some(vc) => self
                .tables
                .borrow()
                .get(table)
                .and_then(|r| r.get(index))
                .and_then(|row| row.get(vc))
                .map(|v| v.as_int())
                .unwrap_or(0),
            None => 0,
        }
    }
}

impl Backend for MemoryBackend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError> {
        let idx = match self.find_index(table, key) {
            Some(i) => i,
            None => return Ok(None),
        };
        Ok(self
            .tables
            .borrow()
            .get(table)
            .and_then(|r| r.get(idx))
            .cloned())
    }

    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError> {
        let mut tables = self.tables.borrow_mut();
        let rows = tables
            .get_mut(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        if rows
            .iter()
            .any(|r| r.first().map(|v| v.as_int()) == Some(key))
        {
            return Err(DbError::Conflict);
        }
        rows.push(values);
        let index = rows.len() - 1;
        drop(tables);
        self.undo.borrow_mut().push(Undo::Insert {
            table: table.to_string(),
            index,
        });
        Ok(())
    }

    fn update(
        &self,
        table: &str,
        key: i64,
        expected_version: Option<i64>,
        values: Vec<Value>,
    ) -> Result<(), DbError> {
        let index = self.find_index(table, key).ok_or(DbError::NotFound)?;
        if let Some(ev) = expected_version {
            if self.current_version(table, index) != ev {
                return Err(DbError::Conflict);
            }
        }
        let old = {
            let mut tables = self.tables.borrow_mut();
            let rows = tables
                .get_mut(table)
                .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
            let old = rows[index].clone();
            rows[index] = values;
            old
        };
        self.undo.borrow_mut().push(Undo::Update {
            table: table.to_string(),
            index,
            old,
        });
        Ok(())
    }

    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError> {
        Ok(self.tables.borrow().get(table).cloned().unwrap_or_default())
    }

    fn begin(&self) -> Result<(), DbError> {
        Ok(())
    }

    fn commit(&self) -> Result<(), DbError> {
        self.undo.borrow_mut().clear();
        Ok(())
    }

    fn rollback(&self) -> Result<(), DbError> {
        let entries: Vec<Undo> = self.undo.borrow_mut().drain(..).rev().collect();
        for e in entries {
            let mut tables = self.tables.borrow_mut();
            match e {
                Undo::Insert { table, index } => {
                    if let Some(rows) = tables.get_mut(&table) {
                        if index < rows.len() {
                            rows.remove(index);
                        }
                    }
                }
                Undo::Update { table, index, old } => {
                    if let Some(rows) = tables.get_mut(&table) {
                        if index < rows.len() {
                            rows[index] = old;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// 类型化的表视图：把后端的行转成实体类型。
pub struct Table<T> {
    backend: Arc<Mutex<dyn Backend>>,
    table: &'static str,
    to_values: fn(&T) -> Vec<Value>,
    from_values: fn(&[Value]) -> T,
}

impl<T: Entity> Table<T> {
    pub fn new(
        backend: Arc<Mutex<dyn Backend>>,
        table: &'static str,
        to_values: fn(&T) -> Vec<Value>,
        from_values: fn(&[Value]) -> T,
    ) -> Self {
        Table {
            backend,
            table,
            to_values,
            from_values,
        }
    }

    pub fn get(&self, key: i64) -> Result<Option<T>, DbError> {
        let row = self.backend.lock().unwrap().get(self.table, key)?;
        Ok(row.as_ref().map(|v| (self.from_values)(v)))
    }

    pub fn rows(&self) -> Result<Vec<T>, DbError> {
        let rows = self.backend.lock().unwrap().rows(self.table)?;
        Ok(rows.iter().map(|v| (self.from_values)(v)).collect())
    }

    pub fn insert(&self, row: T) -> Result<T, DbError> {
        let key = row.key();
        let values = (self.to_values)(&row);
        self.backend
            .lock()
            .unwrap()
            .insert(self.table, key, values)?;
        Ok(row)
    }

    pub fn update(
        &self,
        key: i64,
        expected_version: Option<i64>,
        f: impl FnOnce(&mut T),
    ) -> Result<(), DbError> {
        let mut current = self.get(key)?.ok_or(DbError::NotFound)?;
        if let Some(ev) = expected_version {
            if current.version() != ev {
                return Err(DbError::Conflict);
            }
        }
        f(&mut current);
        let values = (self.to_values)(&current);
        self.backend
            .lock()
            .unwrap()
            .update(self.table, key, expected_version, values)
    }
}

/// Outbox 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEvent {
    pub name: String,
    pub payload: Vec<String>,
}

/// 契约断言：违反时 panic。
///
/// `context` 携带可喂回 AI 的上下文（规则名、阶段、before/after 快照）。
pub fn assert_or_panic(cond: bool, msg: &str, context: &str) {
    if !cond {
        panic!("契约被违反: {} | 上下文: {}", msg, context);
    }
}

/// 状态跃迁守卫：不在合法跃迁集合内则报错。
pub fn transition_guard(from: &str, to: &str, allowed: &[(&str, &str)]) -> Result<(), String> {
    if allowed.iter().any(|(f, t)| *f == from && *t == to) {
        return Ok(());
    }
    Err(format!(
        "非法状态跃迁 {} -> {}（合法跃迁集合: {:?}）",
        from, to, allowed
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default, Debug, PartialEq)]
    struct Row {
        id: i64,
        qty: i64,
        version: i64,
    }
    impl Entity for Row {
        fn key(&self) -> i64 {
            self.id
        }
        fn version(&self) -> i64 {
            self.version
        }
    }

    fn to_values(r: &Row) -> Vec<Value> {
        vec![Value::Int(r.id), Value::Int(r.qty), Value::Int(r.version)]
    }

    fn from_values(v: &[Value]) -> Row {
        Row {
            id: v[0].as_int(),
            qty: v[1].as_int(),
            version: v[2].as_int(),
        }
    }

    fn memory() -> Arc<Mutex<dyn Backend>> {
        let schema = Schema {
            tables: vec![TableSchema {
                name: "Row".to_string(),
                columns: vec![
                    ColumnSchema {
                        name: "id".into(),
                        ty: ColumnTy::BigInt,
                    },
                    ColumnSchema {
                        name: "qty".into(),
                        ty: ColumnTy::BigInt,
                    },
                    ColumnSchema {
                        name: "version".into(),
                        ty: ColumnTy::BigInt,
                    },
                ],
                version_col: Some(2),
            }],
        };
        Arc::new(Mutex::new(MemoryBackend::new(schema))) as Arc<Mutex<dyn Backend>>
    }

    fn row_table(backend: &Arc<Mutex<dyn Backend>>) -> Table<Row> {
        Table::new(Arc::clone(backend), "Row", to_values, from_values)
    }

    #[test]
    fn memory_backend_insert_get_roundtrip() {
        let backend = memory();
        let t = row_table(&backend);
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 0,
        })
        .unwrap();
        assert_eq!(t.get(1).ok().flatten().map(|r| r.qty), Some(10));
    }

    #[test]
    fn memory_backend_update_and_rollback() {
        let backend = memory();
        let t = row_table(&backend);
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 0,
        })
        .unwrap();
        backend.lock().unwrap().commit().unwrap();
        backend.lock().unwrap().begin().unwrap();
        t.update(1, Some(0), |r| r.qty = 5).unwrap();
        backend.lock().unwrap().rollback().unwrap();
        assert_eq!(t.get(1).ok().flatten().map(|r| r.qty), Some(10));
    }

    #[test]
    fn memory_backend_version_conflict() {
        let backend = memory();
        let t = row_table(&backend);
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 3,
        })
        .unwrap();
        let r = t.update(1, Some(0), |r| r.qty = 5);
        assert!(matches!(r, Err(DbError::Conflict)));
    }

    #[test]
    fn assert_with_context_reports_rule_and_snapshot() {
        let r = std::panic::catch_unwind(|| {
            assert_or_panic(
                false,
                "ensures violated: qty >= 1",
                "rule=R phase=ensures before={sku: Some(SkuRow { qty: 0 })}",
            );
        });
        assert!(r.is_err());
    }

    #[test]
    fn transition_guard_accepts_allowed_and_rejects_illegal() {
        let allowed = [("Pending", "Reserved"), ("Reserved", "Consumed")];
        assert!(transition_guard("Pending", "Reserved", &allowed).is_ok());
        let e = transition_guard("Pending", "Consumed", &allowed).unwrap_err();
        assert!(e.contains("Pending") && e.contains("Consumed"), "{}", e);
    }

    #[test]
    fn memory_backend_insert_duplicate_conflicts() {
        let backend = memory();
        let t = row_table(&backend);
        t.insert(Row {
            id: 1,
            qty: 1,
            version: 0,
        })
        .unwrap();
        let r = t.insert(Row {
            id: 1,
            qty: 2,
            version: 0,
        });
        assert!(matches!(r, Err(DbError::Conflict)));
    }

    #[test]
    fn memory_backend_update_missing_row_is_not_found() {
        let backend = memory();
        let t = row_table(&backend);
        let r = t.update(42, None, |r| r.qty = 0);
        assert!(matches!(r, Err(DbError::NotFound)));
    }
}
