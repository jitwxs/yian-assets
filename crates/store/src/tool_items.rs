//! 工具数据：每个工具的条目是一段 JSON，和账本分开存放。

use rusqlite::params;

use crate::{Store, StoreError};

/// 工具数据的格式版本。和备份格式的版本一致；旧版本的数据归档保留，不迁移。
pub const TOOLS_SCHEMA: i32 = 3;
const TOOLS_SCHEMA_KEY: &str = "tools_schema";

impl Store {
    /// 某个工具的全部条目，按添加顺序。
    pub fn tool_items(&self, tool: &str) -> Result<Vec<(i64, String)>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, payload FROM tool_item WHERE tool = ?1 ORDER BY id")?;
        let rows = statement.query_map([tool], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 因格式升级而归档保留的旧条目数。
    pub fn archived_tool_item_count(&self) -> Result<usize, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT COUNT(*) FROM tool_item_archive", [], |row| {
                row.get::<_, i64>(0)
            })? as usize)
    }

    /// 新增（`id` 为 `None`）或更新一个条目，返回它的 id。
    pub fn save_tool_item(
        &self,
        tool: &str,
        id: Option<i64>,
        payload: &str,
    ) -> Result<i64, StoreError> {
        match id {
            Some(id) => {
                self.connection.execute(
                    "UPDATE tool_item SET payload = ?1 WHERE id = ?2 AND tool = ?3",
                    params![payload, id, tool],
                )?;
                Ok(id)
            }
            None => {
                self.connection.execute(
                    "INSERT INTO tool_item (tool, payload) VALUES (?1, ?2)",
                    params![tool, payload],
                )?;
                Ok(self.connection.last_insert_rowid())
            }
        }
    }

    pub fn delete_tool_item(&self, id: i64) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM tool_item WHERE id = ?1", [id])?;
        Ok(())
    }

    /// 检查工具数据的格式版本。
    ///
    /// 来自更新版本时报错，不读也不写，免得旧版应用毁掉新数据。来自旧版本时，
    /// 旧条目整体移进 `tool_item_archive` 保留（不迁移），再记下当前版本。返回是否归档过。
    pub(crate) fn ensure_tools_schema(&mut self) -> Result<bool, StoreError> {
        let current = self.meta(TOOLS_SCHEMA_KEY)?;
        let version = current.as_deref().and_then(|text| text.parse::<i32>().ok());
        if version == Some(TOOLS_SCHEMA) {
            return Ok(false);
        }
        if let Some(found) = version
            && found > TOOLS_SCHEMA
        {
            return Err(StoreError::ToolsTooNew {
                found,
                supported: TOOLS_SCHEMA,
            });
        }
        let transaction = self.connection.transaction()?;
        let archived = transaction.execute(
            "INSERT INTO tool_item_archive (schema, tool, payload, archived)
             SELECT ?1, tool, payload, ?2 FROM tool_item ORDER BY id",
            params![version, chrono::Local::now().to_rfc3339()],
        )?;
        transaction.execute("DELETE FROM tool_item", [])?;
        transaction.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![TOOLS_SCHEMA_KEY, TOOLS_SCHEMA.to_string()],
        )?;
        transaction.commit()?;
        Ok(archived > 0)
    }

    /// 在一个事务里整体替换工具数据：先按顺序写 `first` 里的 `(工具, 内容)`，
    /// 再写 `rest(ids)` 给出的条目；`ids` 和 `first` 一一对应，后者可以引用前者的 id。
    pub fn replace_tool_items(
        &mut self,
        first: &[(String, String)],
        rest: impl FnOnce(&[i64]) -> Vec<(String, String)>,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        write_tool_items(&transaction, first, rest)?;
        transaction.commit()?;
        Ok(())
    }

    /// 有没有工具数据（不含归档）。
    pub fn has_tool_items(&self) -> Result<bool, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT EXISTS (SELECT 1 FROM tool_item)", [], |row| {
                row.get(0)
            })?)
    }
}

pub(crate) fn write_tool_items(
    transaction: &rusqlite::Transaction<'_>,
    first: &[(String, String)],
    rest: impl FnOnce(&[i64]) -> Vec<(String, String)>,
) -> Result<(), StoreError> {
    transaction.execute("DELETE FROM tool_item", [])?;
    let mut ids = Vec::with_capacity(first.len());
    for (tool, payload) in first {
        transaction.execute(
            "INSERT INTO tool_item (tool, payload) VALUES (?1, ?2)",
            params![tool, payload],
        )?;
        ids.push(transaction.last_insert_rowid());
    }
    for (tool, payload) in rest(&ids) {
        transaction.execute(
            "INSERT INTO tool_item (tool, payload) VALUES (?1, ?2)",
            params![tool, payload],
        )?;
    }
    Ok(())
}
