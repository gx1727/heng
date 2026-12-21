//! Heng 运行时：表、undo 日志与契约断言辅助。
//!
//! 本模块**自包含**（只用 std），并被 `include_str!` 复制进生成的 cargo 项目，
//! 因此生成的项目零外部依赖。
#![allow(dead_code)]

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

/// 实体：表的行类型必须能给出自己的键与版本。
pub trait Entity: Clone + Default {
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
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NotFound => write!(f, "记录不存在"),
            DbError::Conflict => write!(f, "并发冲突：版本不匹配"),
            DbError::Invariant(m) => write!(f, "不变量被违反: {}", m),
        }
    }
}

impl std::error::Error for DbError {}

/// 一次可撤销的操作。
enum UndoEntry<T> {
    /// 插入：撤销时移除该下标的行。
    Insert(usize),
    /// 更新：撤销时恢复旧值。
    Update(usize, T),
}

/// 表：行集合 + undo 日志。
///
/// 克隆 `Table` 会共享同一份数据与 undo 日志（因此 ctx 持有多个表引用时
/// 事务提交/回滚能覆盖全部改动）。
pub struct Table<T: Entity> {
    rows: Rc<RefCell<Vec<T>>>,
    undo: Rc<RefCell<Vec<UndoEntry<T>>>>,
}

impl<T: Entity> Table<T> {
    pub fn new() -> Self {
        Table {
            rows: Rc::new(RefCell::new(Vec::new())),
            undo: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// 按主键读取一行（返回副本）。
    pub fn get(&self, key: i64) -> Option<T> {
        self.rows.borrow().iter().find(|r| r.key() == key).cloned()
    }

    /// 全部行（副本）。
    pub fn rows(&self) -> Vec<T> {
        self.rows.borrow().clone()
    }

    /// 插入一行。主键已存在则冲突。
    pub fn insert(&self, row: T) -> Result<T, DbError> {
        let key = row.key();
        if self.get(key).is_some() {
            return Err(DbError::Conflict);
        }
        let mut v = self.rows.borrow_mut();
        v.push(row.clone());
        let index = v.len() - 1;
        drop(v);
        self.undo.borrow_mut().push(UndoEntry::Insert(index));
        Ok(row)
    }

    /// 更新一行。`expected_version` 给出时做乐观锁检查。
    pub fn update(
        &self,
        key: i64,
        expected_version: Option<i64>,
        f: impl FnOnce(&mut T),
    ) -> Result<(), DbError> {
        let mut v = self.rows.borrow_mut();
        let index = match v.iter().position(|r| r.key() == key) {
            Some(i) => i,
            None => return Err(DbError::NotFound),
        };
        let old = v[index].clone();
        if let Some(ev) = expected_version {
            if old.version() != ev {
                return Err(DbError::Conflict);
            }
        }
        f(&mut v[index]);
        let updated = v[index].clone();
        drop(v);
        let _ = updated;
        self.undo.borrow_mut().push(UndoEntry::Update(index, old));
        Ok(())
    }

    /// 提交：丢弃 undo 日志。
    pub fn commit(&self) {
        self.undo.borrow_mut().clear();
    }

    /// 回滚：逆序撤销全部操作。
    pub fn rollback(&self) {
        let mut undo = self.undo.borrow_mut();
        let entries: Vec<UndoEntry<T>> = undo.drain(..).rev().collect();
        drop(undo);
        for e in entries {
            match e {
                UndoEntry::Insert(index) => {
                    let mut v = self.rows.borrow_mut();
                    if index < v.len() {
                        v.remove(index);
                    }
                }
                UndoEntry::Update(index, old) => {
                    let mut v = self.rows.borrow_mut();
                    if index < v.len() {
                        v[index] = old;
                    }
                }
            }
        }
    }
}

impl<T: Entity> Clone for Table<T> {
    /// 克隆共享同一份数据与 undo 日志。
    fn clone(&self) -> Self {
        Table {
            rows: Rc::clone(&self.rows),
            undo: Rc::clone(&self.undo),
        }
    }
}

impl<T: Entity> Default for Table<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Outbox 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEvent {
    pub name: String,
    pub payload: Vec<String>,
}

/// 契约断言：违反时 panic（带上可读消息）。
pub fn assert_or_panic(cond: bool, msg: &str) {
    if !cond {
        panic!("契约被违反: {}", msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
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

    #[test]
    fn insert_and_get() {
        let t: Table<Row> = Table::new();
        let row = Row {
            id: 1,
            qty: 10,
            version: 0,
        };
        t.insert(row.clone()).unwrap();
        t.commit();
        assert_eq!(t.get(1).map(|r| r.qty), Some(10));
    }

    #[test]
    fn update_applies_change() {
        let t: Table<Row> = Table::new();
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 0,
        })
        .unwrap();
        t.update(1, Some(0), |r| r.qty -= 3).unwrap();
        t.commit();
        assert_eq!(t.get(1).map(|r| r.qty), Some(7));
    }

    #[test]
    fn rollback_restores_previous_state() {
        let t: Table<Row> = Table::new();
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 0,
        })
        .unwrap();
        // 插入已提交，不再参与回滚；此处只验证「更新被撤销」。
        t.commit();
        t.update(1, Some(0), |r| r.qty = 0).unwrap();
        t.rollback();
        assert_eq!(t.get(1).map(|r| r.qty), Some(10));
    }

    #[test]
    fn update_with_wrong_version_conflicts() {
        let t: Table<Row> = Table::new();
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 3,
        })
        .unwrap();
        let r = t.update(1, Some(0), |r| r.qty = 0);
        assert!(matches!(r, Err(DbError::Conflict)));
    }

    #[test]
    fn update_missing_row_is_not_found() {
        let t: Table<Row> = Table::new();
        let r = t.update(42, None, |r| r.qty = 0);
        assert!(matches!(r, Err(DbError::NotFound)));
    }

    #[test]
    fn rollback_removes_inserted_row() {
        let t: Table<Row> = Table::new();
        t.insert(Row {
            id: 1,
            qty: 10,
            version: 0,
        })
        .unwrap();
        t.rollback();
        assert!(t.get(1).is_none());
    }

    #[test]
    fn cloned_table_shares_data_and_undo() {
        let t: Table<Row> = Table::new();
        let t2 = t.clone();
        t2.insert(Row {
            id: 7,
            qty: 1,
            version: 0,
        })
        .unwrap();
        assert_eq!(t.get(7).map(|r| r.qty), Some(1));
        t2.rollback();
        assert!(t.get(7).is_none());
    }
}
