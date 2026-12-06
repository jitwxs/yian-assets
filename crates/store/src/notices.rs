//! 通知：只增不删。导入备份时整体清空，历史从导入时刻重新累积。

use rusqlite::params;

use crate::{Store, StoreError};

/// 一条通知，所有字段都是文本，含义见 `tools::Notice`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeRow {
    pub key: String,
    pub kind: String,
    pub source: String,
    pub title: String,
    pub amount: Option<String>,
    pub currency: Option<String>,
    pub due: String,
    pub created: String,
    pub resolved: Option<String>,
    pub orphaned: bool,
}

impl Store {
    pub fn notices(&self) -> Result<Vec<NoticeRow>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT key, kind, source, title, amount, currency, due, created, resolved, orphaned
             FROM notice ORDER BY due, key",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(NoticeRow {
                key: row.get(0)?,
                kind: row.get(1)?,
                source: row.get(2)?,
                title: row.get(3)?,
                amount: row.get(4)?,
                currency: row.get(5)?,
                due: row.get(6)?,
                created: row.get(7)?,
                resolved: row.get(8)?,
                orphaned: row.get::<_, i64>(9)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 新增或更新，在一个事务里完成。没有删除。
    pub fn save_notices(&mut self, notices: &[NoticeRow]) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        for notice in notices {
            transaction.execute(
                "INSERT INTO notice
                    (key, kind, source, title, amount, currency, due, created, resolved, orphaned)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(key) DO UPDATE SET
                    title = excluded.title, amount = excluded.amount,
                    currency = excluded.currency, resolved = excluded.resolved,
                    orphaned = excluded.orphaned",
                params![
                    notice.key,
                    notice.kind,
                    notice.source,
                    notice.title,
                    notice.amount,
                    notice.currency,
                    notice.due,
                    notice.created,
                    notice.resolved,
                    i64::from(notice.orphaned),
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// 只在整体替换账本和工具数据时清空。
    pub fn clear_notices(&self) -> Result<(), StoreError> {
        self.connection.execute("DELETE FROM notice", [])?;
        Ok(())
    }
}
