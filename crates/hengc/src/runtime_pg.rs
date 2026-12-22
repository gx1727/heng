//! PostgreSQL 存储后端（仅在 `--db postgres` 模式下被复制进生成项目）。
//!
//! 依赖 `postgres`（同步客户端）。事务用 PG 原生 BEGIN/COMMIT/ROLLBACK；
//! 乐观锁用 `UPDATE ... WHERE id = $n AND version = $m`。
#![allow(dead_code)]

use std::cell::{Cell, RefCell};

use postgres::types::ToSql;
use postgres::{Client, NoTls};

use crate::runtime::{Backend, ColumnTy, DbError, Schema, TableSchema, Value};

/// 参数值（用于绑定到 PG）。
enum PgParam {
    Int(i64),
    Text(String),
    Bool(bool),
}

impl PgParam {
    fn as_sql(&self) -> &(dyn ToSql + Sync) {
        match self {
            PgParam::Int(v) => v,
            PgParam::Text(v) => v,
            PgParam::Bool(v) => v,
        }
    }
}

pub struct PgBackend {
    client: RefCell<Client>,
    schema: Schema,
    in_tx: Cell<bool>,
}

impl PgBackend {
    pub fn new(url: &str, schema: Schema) -> Result<Self, DbError> {
        let client = Client::connect(url, NoTls).map_err(|e| DbError::Backend(e.to_string()))?;
        let backend = PgBackend {
            client: RefCell::new(client),
            schema,
            in_tx: Cell::new(false),
        };
        backend.create_tables()?;
        Ok(backend)
    }

    fn create_tables(&self) -> Result<(), DbError> {
        let mut client = self.client.borrow_mut();
        for t in &self.schema.tables {
            let cols: Vec<String> = t
                .columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let ty = match c.ty {
                        ColumnTy::BigInt => "BIGINT NOT NULL DEFAULT 0",
                        ColumnTy::Text => "TEXT NOT NULL DEFAULT ''",
                        ColumnTy::Bool => "BOOLEAN NOT NULL DEFAULT false",
                    };
                    if i == 0 {
                        // 第一列是主键（唯一约束），保证重复插入被拒绝。
                        format!("\"{}\" BIGINT NOT NULL PRIMARY KEY", c.name)
                    } else {
                        format!("\"{}\" {}", c.name, ty)
                    }
                })
                .collect();
            let sql = format!(
                "CREATE TABLE IF NOT EXISTS \"{}\" ({})",
                t.name,
                cols.join(", ")
            );
            client
                .batch_execute(&sql)
                .map_err(|e| DbError::Backend(e.to_string()))?;
        }
        Ok(())
    }

    fn table_of(&self, name: &str) -> Option<&TableSchema> {
        self.schema.tables.iter().find(|t| t.name == name)
    }

    fn params_of(values: &[Value]) -> Vec<PgParam> {
        values
            .iter()
            .map(|v| match v {
                Value::Int(i) => PgParam::Int(*i),
                Value::Text(s) => PgParam::Text(s.clone()),
                Value::Bool(b) => PgParam::Bool(*b),
                Value::Null => PgParam::Int(0),
            })
            .collect()
    }

    fn quoted_columns(ts: &TableSchema) -> String {
        ts.columns
            .iter()
            .map(|c| format!("\"{}\"", c.name))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn read_row(ts: &TableSchema, row: &postgres::Row) -> Vec<Value> {
        let mut out = Vec::new();
        for (i, c) in ts.columns.iter().enumerate() {
            let v = match c.ty {
                ColumnTy::BigInt => row
                    .try_get::<_, i64>(i)
                    .map(Value::Int)
                    .unwrap_or(Value::Null),
                ColumnTy::Text => row
                    .try_get::<_, String>(i)
                    .map(Value::Text)
                    .unwrap_or(Value::Null),
                ColumnTy::Bool => row
                    .try_get::<_, bool>(i)
                    .map(Value::Bool)
                    .unwrap_or(Value::Null),
            };
            out.push(v);
        }
        out
    }
}

impl Backend for PgBackend {
    fn get(&self, table: &str, key: i64) -> Result<Option<Vec<Value>>, DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let sql = format!(
            "SELECT {} FROM \"{}\" WHERE \"{}\" = $1",
            Self::quoted_columns(ts),
            table,
            ts.columns[0].name
        );
        let rows = self
            .client
            .borrow_mut()
            .query(&sql, &[&key])
            .map_err(|e| DbError::Backend(e.to_string()))?;
        match rows.first() {
            Some(row) => Ok(Some(Self::read_row(ts, row))),
            None => Ok(None),
        }
    }

    fn insert(&self, table: &str, _key: i64, values: Vec<Value>) -> Result<(), DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let placeholders: Vec<String> = (1..=values.len()).map(|i| format!("${}", i)).collect();
        let sql = format!(
            "INSERT INTO \"{}\" ({}) VALUES ({}) ON CONFLICT DO NOTHING",
            table,
            Self::quoted_columns(ts),
            placeholders.join(", ")
        );
        let params = Self::params_of(&values);
        let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p.as_sql()).collect();
        let rows = self
            .client
            .borrow_mut()
            .execute(&sql, &refs)
            .map_err(|e| DbError::Backend(e.to_string()))?;
        if rows == 0 {
            return Err(DbError::Conflict);
        }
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
        let sets: Vec<String> = (0..values.len())
            .map(|i| format!("\"{}\" = ${}", ts.columns[i].name, i + 1))
            .collect();
        let mut sql = format!("UPDATE \"{}\" SET {}", table, sets.join(", "));
        sql.push_str(&format!(
            " WHERE \"{}\" = ${}",
            ts.columns[0].name,
            values.len() + 1
        ));
        let mut params = Self::params_of(&values);
        params.push(PgParam::Int(key));
        if let (Some(vc), Some(ev)) = (ts.version_col, expected_version) {
            sql.push_str(&format!(
                " AND \"{}\" = ${}",
                ts.columns[vc].name,
                values.len() + 2
            ));
            params.push(PgParam::Int(ev));
        }
        let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p.as_sql()).collect();
        let rows = self
            .client
            .borrow_mut()
            .execute(&sql, &refs)
            .map_err(|e| DbError::Backend(e.to_string()))?;
        if rows == 0 {
            return Err(DbError::Conflict);
        }
        Ok(())
    }

    fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, DbError> {
        let ts = self
            .table_of(table)
            .ok_or_else(|| DbError::Backend(format!("未知表 {}", table)))?;
        let sql = format!(
            "SELECT {} FROM \"{}\"",
            Self::quoted_columns(ts),
            table
        );
        let rows = self
            .client
            .borrow_mut()
            .query(&sql, &[])
            .map_err(|e| DbError::Backend(e.to_string()))?;
        Ok(rows.iter().map(|r| Self::read_row(ts, r)).collect())
    }

    fn begin(&self) -> Result<(), DbError> {
        if self.in_tx.get() {
            return Ok(());
        }
        self.client
            .borrow_mut()
            .batch_execute("BEGIN")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(true);
        Ok(())
    }

    fn commit(&self) -> Result<(), DbError> {
        if !self.in_tx.get() {
            return Ok(());
        }
        self.client
            .borrow_mut()
            .batch_execute("COMMIT")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(false);
        Ok(())
    }

    fn rollback(&self) -> Result<(), DbError> {
        if !self.in_tx.get() {
            return Ok(());
        }
        self.client
            .borrow_mut()
            .batch_execute("ROLLBACK")
            .map_err(|e| DbError::Backend(e.to_string()))?;
        self.in_tx.set(false);
        Ok(())
    }
}
