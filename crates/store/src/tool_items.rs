//! 工具数据：每个工具的条目是一段 JSON，和账本分开存放。

use rusqlite::params;

use crate::{Store, StoreError};

impl Store {
    /// 某个工具的全部条目，按添加顺序。
    pub fn tool_items(&self, tool: &str) -> Result<Vec<(i64, String)>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, payload FROM tool_item WHERE tool = ?1 ORDER BY id")?;
        let rows = statement.query_map([tool], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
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

    /// 有没有工具数据。
    pub fn has_tool_items(&self) -> Result<bool, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT EXISTS (SELECT 1 FROM tool_item)", [], |row| {
                row.get(0)
            })?)
    }
}
