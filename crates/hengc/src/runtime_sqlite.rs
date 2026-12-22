//! SQLite 存储后端（仅在 `--db sqlite` 模式下被复制进生成项目）。
//!
//! 依赖 `rusqlite`（bundled）。事务用 SQLite 原生 BEGIN/COMMIT/ROLLBACK；
//! 乐观锁用 `UPDATE ... WHERE key = ? AND version = ?`。
#![allow(dead_code)]

use std::cell::{Cell, RefCell};

use rusqlite::{params, Connection};

use crate::runtime::{Backend, DbError, Schema, TableSchema, Value};

pub struct SqliteBackend {
    conn: RefCell<Connection>,
    schema: Schema,
    in_tx: Cell<bool>,
}

impl SqliteBackend {
    pub fn new(path: &str, schema: Schema) -> Result<Self, DbError> {
        let conn = Connection::open(path).map_err(|e| DbError::Backend(e.to_string()))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let backend = SqliteBackend {
            conn: RefCell::new(conn),
            schema,
            in_tx: Cell::new(false),
        };
        backend.create_tables()?;
        Ok(backend)
    }

    fn create_tables(&self) -> Result<(), DbError> {
        let conn = self.conn.borrow();
        for t in &self.schema.tables {
            // 第一列是主键（唯一约束），保证重复插入被拒绝。
            let cols: Vec<String> = t
                .columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    if i == 0 {
                        format!("\"{}\" INTEGER NOT NULL PRIMARY KEY", c.name)
                    } else {
                        format!("\"{}\" INTEGER NOT NULL DEFAULT 0", c.name)
                    }
                })
                .collect();
            let sql = format!(
                "CREATE TABLE IF NOT EXISTS \"{}\" ({})",
                t.name,
                cols.join(", ")
            );
            conn.execute_batch(&sql)
                .map_err(|e| DbError::Backend(e.to_string()))?;
        }
        Ok(())
    }

    fn to_sql(v: &Value) -> rusqlite::types::Value {
        match v {
            Value::Int(i) => rusqlite::types::Value::Integer(*i),
            Value::Text(s) => rusqlite::types::Value::Text(s.clone()),
            Value::Bool(b) => rusqlite::types::Value::Integer(*b as i64),
            Value::Null => rusqlite::types::Value::Null,
        }
    }

    fn from_sql(v: rusqlite::types::ValueRef<'_>) -> Value {
        match v {
            rusqlite::types::ValueRef::Integer(i) => Value::Int(i),
            rusqlite::types::ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).to_string()),
            rusqlite::types::ValueRef::Real(f) => Value::Int(f as i64),
            _ => Value::Null,
        }
    }

    fn table_of(&self, name: &str) -> Option<&TableSchema> {
        self.schema.tables.iter().find(|t| t.name == name)
    }

    fn row_to_values(
        ts: &TableSchema,
        row: &rusqlite::Row<'_>,
    ) -> Result<Vec<Value>, DbError> {
        let mut out = Vec::new();
        for i in 0..ts.columns.len() {
            let v = row
                .get_ref(i)
                .map_err(|e| DbError::Backend(e.to_string()))?;
            out.push(Self::from_sql(v));
        }
        Ok(out)
    }
}

/// 列名加引号（部分名字是 SQL 保留字）。
fn quoted_columns(ts: &TableSchema) -> String {
    ts.columns
        .iter()
        .map(|c| format!("\"{}\"", c.name))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Backend for SqliteBackend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let sql = format!(
            "SELECT {} FROM \"{}\" WHERE \"{}\" = ?1",
            quoted_columns(ts),
            table,
            ts.columns[0].name
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let mut rows = stmt
            .query(params![key])
            .map_err(|e| DbError::Backend(e.to_string()))?;
        match rows.next().map_err(|e| DbError::Backend(e.to_string()))? {
            Some(row) => Ok(Some(Self::row_to_values(ts, &row)?)),
            None => Ok(None),
        }
    }

    fn insert(&self, table: &str, key: i64, values: Vec<Value>) -> Result<(), DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let placeholders: Vec<String> = (1..=values.len()).map(|i| format!("?{}", i)).collect();
        let sql = format!(
            "INSERT INTO \"{}\" ({}) VALUES ({})",
            table,
            quoted_columns(ts),
            placeholders.join(", ")
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let refs: Vec<rusqlite::types::Value> = values.iter().map(Self::to_sql).collect();
        stmt.execute(rusqlite::params_from_iter(refs))
            .map_err(|e| {
                if e.to_string().contains("UNIQUE") {
                    DbError::Conflict
                } else {
                    DbError::Backend(e.to_string())
                }
            })?;
        Ok(())
    }

    fn update(
        &self,
        table: &str,
        key: i64,
        expected_version: Option<i64>,
        values: Vec<Value>,
    ) -> Result<(), DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let sets: Vec<String> = (0..values.len())
            .map(|i| format!("\"{}\" = ?{}", ts.columns[i].name, i + 1))
            .collect();
        let mut sql = format!("UPDATE {} SET {}", table, sets.join(", "));
        let mut args: Vec<Box<dyn rusqlite::ToSql>> =
            values.iter().map(|v| Box::new(Self::to_sql(v)) as Box<dyn rusqlite::ToSql>).collect();
        sql.push_str(&format!(
            " WHERE \"{}\" = ?{}",
            ts.columns[0].name,
            values.len() + 1
        ));
        args.push(Box::new(key));
        if let (Some(vc), Some(ev)) = (ts.version_col, expected_version) {
            sql.push_str(&format!(
                " AND \"{}\" = ?{}",
                ts.columns[vc].name,
                values.len() + 2
            ));
            args.push(Box::new(ev));
        }
        let n = conn
            .execute(&sql, rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())))
            .map_err(|e| DbError::Backend(e.to_string()))?;
        if n == 0 {
            return Err(DbError::Conflict);
        }
        Ok(())
    }

    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let conn = self.conn.borrow();
        let sql = format!("SELECT {} FROM \"{}\"", quoted_columns(ts), table);
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let mut rows = stmt
            .query([])
            .map_err(|e| DbError::Backend(e.to_string()))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(|e| DbError::Backend(e.to_string()))? {
            out.push(Self::row_to_values(ts, &row)?);
        }
        Ok(out)
    }

    fn begin(&self) -> Result<(), DbError> {
        if self.in_tx.get() {
            return Ok(());
        }
        self.conn
            .borrow()
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(true);
        Ok(())
    }

    fn commit(&self) -> Result<(), DbError> {
        if !self.in_tx.get() {
            return Ok(());
        }
        self.conn
            .borrow()
            .execute_batch("COMMIT")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(false);
        Ok(())
    }

    fn rollback(&self) -> Result<(), DbError> {
        if !self.in_tx.get() {
            return Ok(());
        }
        self.conn
            .borrow()
            .execute_batch("ROLLBACK")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(false);
        Ok(())
    }
}
