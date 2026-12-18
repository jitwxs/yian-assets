//! Complete, human-readable SQLite snapshot. The fixed table allowlist prevents
//! backup files from supplying SQL or changing the database schema.
use std::collections::BTreeMap;

use rusqlite::{
    Connection, params_from_iter,
    types::{Value as SqlValue, ValueRef},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{LATEST_VERSION, Store, StoreError};

const FORMAT: &str = "yian-full-backup";
/// 早期只含账本和工具数据的备份格式，已不再导入。
const LEGACY_FORMAT: &str = "yian-backup";
const VERSION: u32 = 2;
// Parents must be inserted before children. Deletion happens in reverse order.
const TABLES: &[&str] = &[
    "account",
    "snapshot",
    "holding",
    "setting",
    "meta",
    "bar",
    "price_quote",
    "coverage",
    "tool_item",
    "notice",
    "corporate_event",
    "sqlite_sequence",
];

type Tables = BTreeMap<String, Vec<Map<String, Value>>>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FullBackup {
    format: String,
    version: u32,
    schema_version: i32,
    tables: Tables,
}

fn bad(message: impl Into<String>) -> StoreError {
    StoreError::Corrupt(message.into())
}

fn columns(connection: &Connection, table: &str) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = statement.query_map([], |row| Ok((row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

impl Store {
    /// Export persisted state only. Demo state and unsaved edits exist only in memory.
    pub fn export_full_json(&self) -> Result<String, StoreError> {
        let tx = self.connection.unchecked_transaction()?;
        let actual = {
            let mut query = tx.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND (name NOT LIKE 'sqlite_%' OR name = 'sqlite_sequence') ORDER BY name")?;
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<std::collections::BTreeSet<_>, _>>()?
        };
        let expected = TABLES.iter().map(|name| (*name).to_owned()).collect();
        if actual != expected {
            return Err(bad("database contains unsupported tables"));
        }
        let mut tables = BTreeMap::new();
        for &table in TABLES {
            let fields = columns(&tx, table)?;
            let mut statement = tx.prepare(&format!("SELECT * FROM {table}"))?;
            let mut rows = statement.query([])?;
            let mut records = Vec::new();
            while let Some(row) = rows.next()? {
                let mut record = Map::new();
                for (index, (name, _)) in fields.iter().enumerate() {
                    let value = match row.get_ref(index)? {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(n) => Value::from(n),
                        ValueRef::Real(n) => serde_json::Number::from_f64(n)
                            .map(Value::Number)
                            .ok_or_else(|| bad("non-finite database value"))?,
                        ValueRef::Text(text) => Value::String(
                            std::str::from_utf8(text)
                                .map_err(|_| bad("invalid UTF-8"))?
                                .to_owned(),
                        ),
                        ValueRef::Blob(_) => return Err(bad("unsupported database blob")),
                    };
                    record.insert(name.clone(), value);
                }
                records.push(record);
            }
            tables.insert(table.to_string(), records);
        }
        tx.commit()?;
        serde_json::to_string_pretty(&FullBackup {
            format: FORMAT.into(),
            version: VERSION,
            schema_version: LATEST_VERSION,
            tables,
        })
        .map_err(|error| bad(error.to_string()))
    }

    /// Parse into a separate in-memory database before touching existing data.
    pub fn stage_full_json(text: &str) -> Result<(FullBackup, Store), StoreError> {
        let value: Value = serde_json::from_str(text).map_err(|_| {
            StoreError::UnsupportedBackup(rust_i18n::t!("store.not_backup").into_owned())
        })?;
        // 先看格式和版本，再按结构解析：别的文件或旧版本的备份报得明白些。
        match value.get("format").and_then(Value::as_str) {
            Some(FORMAT) => {}
            Some(LEGACY_FORMAT) => {
                return Err(StoreError::UnsupportedBackup(
                    rust_i18n::t!("store.legacy_backup").into_owned(),
                ));
            }
            _ => {
                return Err(StoreError::UnsupportedBackup(
                    rust_i18n::t!("store.not_backup").into_owned(),
                ));
            }
        }
        let schema = value.get("schema_version").and_then(Value::as_i64);
        if value.get("version").and_then(Value::as_u64) != Some(u64::from(VERSION))
            || schema != Some(i64::from(LATEST_VERSION))
        {
            return Err(StoreError::UnsupportedBackup(
                rust_i18n::t!(
                    "store.backup_version",
                    found = schema.map_or_else(|| "?".to_owned(), |v| v.to_string()),
                    supported = LATEST_VERSION
                )
                .into_owned(),
            ));
        }
        let backup: FullBackup =
            serde_json::from_value(value).map_err(|error| bad(error.to_string()))?;
        if backup.tables.len() != TABLES.len()
            || TABLES.iter().any(|name| !backup.tables.contains_key(*name))
        {
            return Err(bad("missing or unknown database table"));
        }
        let mut staged = Store::open_in_memory()?;
        staged.apply_full(&backup)?;
        staged.load_ledger()?;
        staged.load_price_book()?;
        staged.price_coverage()?;
        Ok((backup, staged))
    }

    /// Replace all persisted rows in one transaction. Caller validates the staged
    /// snapshot and preserves a local backup before invoking this method.
    pub fn apply_full(&mut self, backup: &FullBackup) -> Result<(), StoreError> {
        let tx = self.connection.transaction()?;
        for &table in TABLES.iter().rev() {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        for &table in TABLES {
            if table == "sqlite_sequence" {
                // Inserting AUTOINCREMENT rows above recreates this table's entries.
                tx.execute("DELETE FROM sqlite_sequence", [])?;
            }
            let fields = columns(&tx, table)?;
            if fields.is_empty() {
                return Err(bad("missing database table"));
            }
            let names = fields
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>();
            let placeholders = vec!["?"; names.len()].join(",");
            let sql = format!(
                "INSERT INTO {table} ({}) VALUES ({placeholders})",
                names.join(",")
            );
            let mut insert = tx.prepare(&sql)?;
            for row in &backup.tables[table] {
                if row.len() != fields.len()
                    || fields.iter().any(|(name, _)| !row.contains_key(name))
                {
                    return Err(bad(format!("invalid columns in {table}")));
                }
                let values = fields
                    .iter()
                    .map(|(name, kind)| match &row[name] {
                        Value::Null => Ok(SqlValue::Null),
                        Value::String(text)
                            if kind.eq_ignore_ascii_case("TEXT")
                                || (table == "sqlite_sequence" && name == "name") =>
                        {
                            Ok(SqlValue::Text(text.clone()))
                        }
                        Value::Number(number)
                            if kind.eq_ignore_ascii_case("INTEGER")
                                || (table == "sqlite_sequence" && name == "seq") =>
                        {
                            number
                                .as_i64()
                                .map(SqlValue::Integer)
                                .ok_or_else(|| bad("invalid integer"))
                        }
                        _ => Err(bad(format!("invalid value in {table}.{name}"))),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                insert.execute(params_from_iter(values))?;
            }
        }
        let violation: Option<String> = tx
            .query_row(
                "SELECT 'foreign key violation' FROM pragma_foreign_key_check LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if violation.is_some() {
            return Err(bad("foreign key violation"));
        }
        tx.commit()?;
        Ok(())
    }
}

use rusqlite::OptionalExtension as _;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_round_trip_preserves_rows_and_sequence() {
        let mut source = Store::open_in_memory().unwrap();
        source.replace_ledger(&ledger::demo::ledger()).unwrap();
        source.connection.execute_batch("\
            INSERT INTO setting VALUES ('appearance', 'dark');\
            INSERT INTO meta VALUES ('custom', 'value');\
            INSERT INTO tool_item (id, tool, payload) VALUES (42, 'liabilities', '{}');\
            INSERT INTO notice VALUES ('n', 'recurring_due', 'liability:42', 'title', NULL, NULL, '2024-01-01', '2024-01-01', NULL, 0);\
            INSERT INTO bar VALUES ('TEST', '2024-01-01', '1', '2', '1', '2');\
            INSERT INTO price_quote VALUES ('TEST', '2', 1704067200);\
            INSERT INTO coverage VALUES ('TEST', 'USD', '2024-01-01', '2024-01-01', 1704067200);\
            INSERT INTO corporate_event VALUES ('TEST', '2024-01-01', 'dividend', '1', NULL);\
        ").unwrap();
        let json = source.export_full_json().unwrap();
        let (backup, _) = Store::stage_full_json(&json).unwrap();
        let mut target = Store::open_in_memory().unwrap();
        target.apply_full(&backup).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&json).unwrap(),
            serde_json::from_str::<Value>(&target.export_full_json().unwrap()).unwrap()
        );
        target
            .connection
            .execute(
                "INSERT INTO tool_item (tool, payload) VALUES ('items', '{}')",
                [],
            )
            .unwrap();
        assert!(target.connection.last_insert_rowid() > 42);
    }

    #[test]
    fn empty_ledger_and_tools_only_can_be_backed_up() {
        let source = Store::open_in_memory().unwrap();
        source
            .connection
            .execute(
                "INSERT INTO tool_item (tool, payload) VALUES ('liabilities', '{}')",
                [],
            )
            .unwrap();
        let json = source.export_full_json().unwrap();
        let (_, staged) = Store::stage_full_json(&json).unwrap();
        assert!(staged.load_ledger().unwrap().is_empty());
        assert_eq!(staged.tool_items("liabilities").unwrap().len(), 1);
    }

    #[test]
    fn invalid_backup_cannot_replace_existing_data() {
        let target = Store::open_in_memory().unwrap();
        target.set_setting("appearance", "dark").unwrap();
        let mut backup: Value = serde_json::from_str(&target.export_full_json().unwrap()).unwrap();
        backup["tables"]["setting"][0]["value"] = Value::Bool(true);
        assert!(Store::stage_full_json(&backup.to_string()).is_err());
        assert_eq!(
            target.setting("appearance").unwrap().as_deref(),
            Some("dark")
        );
    }
}
