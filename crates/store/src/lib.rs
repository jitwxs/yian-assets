//! 本机持久化：账本、设置和元数据存在一个 SQLite 文件里。
//!
//! 账本整体替换、整体读取：导入、清空和（之后的）保存快照都在一个事务里完成，
//! 要么全部生效，要么保持原样。

rust_i18n::i18n!("locales", fallback = "en");

mod error;
mod full_backup;
mod notices;
mod prices;
mod rows;
mod schema;
mod tool_items;

use rust_i18n::t;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use ledger::{Account, AccountKind, Ledger, Position, Region, Snapshot};
use rusqlite::{Connection, OptionalExtension as _, params};

use rows::HoldingRow;

pub use error::StoreError;
pub use full_backup::FullBackup;
pub use notices::NoticeRow;
pub use schema::LATEST_VERSION;

const DATABASE_FILE: &str = "yian.db";
const BACKUP_PREFIX: &str = "yian-";
const BACKUP_SUFFIX: &str = ".db";

pub struct Store {
    connection: Connection,
}

impl Store {
    /// 应用数据目录：macOS、Windows、Linux 各用各的惯例位置。
    pub fn data_dir() -> Option<PathBuf> {
        dirs::data_dir().map(|dir| dir.join("yian-assets"))
    }

    pub fn default_path() -> Option<PathBuf> {
        Self::data_dir().map(|dir| dir.join(DATABASE_FILE))
    }

    /// 自动备份放在数据目录下的 `backups/`。
    pub fn default_backup_dir() -> Option<PathBuf> {
        Self::data_dir().map(|dir| dir.join("backups"))
    }

    /// 打开数据库。旧版本的数据库不再读取：整库复制到同目录的
    /// `yian-v{版本}-{时间}.db` 留存，再换成新建的空库，之后从备份导入。
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        let found = schema::version(&connection)?;
        if found > 0 && found < LATEST_VERSION {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let kept =
                path.with_file_name(format!("{BACKUP_PREFIX}v{found}-{stamp}{BACKUP_SUFFIX}"));
            connection.execute("VACUUM INTO ?1", [kept.to_string_lossy().as_ref()])?;
            drop(connection);
            for suffix in ["", "-wal", "-shm"] {
                let mut file = path.as_os_str().to_owned();
                file.push(suffix);
                match fs::remove_file(&file) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error.into());
                    }
                    _ => {}
                }
            }
            return Self::from_connection(Connection::open(path)?);
        }
        Self::from_connection(connection)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut connection: Connection) -> Result<Self, StoreError> {
        connection.pragma_update(None, "foreign_keys", true)?;
        // 内存数据库没有日志文件，设置会被忽略。
        let _: String =
            connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        schema::create(&mut connection)?;
        Ok(Self { connection })
    }

    /// 读取整本账本。读回来的内容会重新校验。
    pub fn load_ledger(&self) -> Result<Ledger, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT name, kind, region FROM account ORDER BY sort_order")?;
        let accounts = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .map(|row| {
                let (name, kind, region) = row?;
                let kind = AccountKind::from_code(&kind).ok_or_else(|| {
                    StoreError::Corrupt(
                        t!(
                            "store.unreadable",
                            what = t!("store.field.account_kind"),
                            value = kind
                        )
                        .into_owned(),
                    )
                })?;
                let region = Region::from_code(&region).ok_or_else(|| {
                    StoreError::Corrupt(
                        t!(
                            "store.unreadable",
                            what = t!("store.field.region"),
                            value = region
                        )
                        .into_owned(),
                    )
                })?;
                Ok(Account::new(name, kind, region))
            })
            .collect::<Result<Vec<_>, StoreError>>()?;

        let mut statement = self.connection.prepare(
            "SELECT snapshot.date, account.name,
                    holding.kind, holding.unit, holding.label, holding.quantity,
                    holding.cost, holding.unit_cost, holding.cost_currency,
                    holding.start_date, holding.maturity_date, holding.apr,
                    holding.nav, holding.nav_date
             FROM snapshot
             LEFT JOIN holding ON holding.snapshot_id = snapshot.id
             LEFT JOIN account ON account.id = holding.account_id
             ORDER BY snapshot.date, holding.id",
        )?;
        let mut snapshots: Vec<(NaiveDate, Vec<Position>)> = Vec::new();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let date_text: String = row.get(0)?;
            let date: NaiveDate = date_text.parse().map_err(|_| {
                StoreError::Corrupt(
                    t!(
                        "store.unreadable",
                        what = t!("store.field.date"),
                        value = date_text
                    )
                    .into_owned(),
                )
            })?;
            if snapshots.last().is_none_or(|(last, _)| *last != date) {
                snapshots.push((date, Vec::new()));
            }
            let Some(account) = row.get::<_, Option<String>>(1)? else {
                continue; // 没有持仓的快照，交给账本校验报告。
            };
            let holding_row = HoldingRow {
                kind: "",
                unit: row.get(3)?,
                label: row.get(4)?,
                quantity: row.get(5)?,
                cost: row.get(6)?,
                unit_cost: row.get(7)?,
                cost_currency: row.get(8)?,
                start_date: row.get(9)?,
                maturity_date: row.get(10)?,
                apr: row.get(11)?,
                nav: row.get(12)?,
                nav_date: row.get(13)?,
            };
            let kind: String = row.get(2)?;
            let holding = rows::from_row(&HoldingRow {
                kind: static_kind(&kind)?,
                ..holding_row
            })?;
            snapshots
                .last_mut()
                .expect("a snapshot was pushed above")
                .1
                .push(Position::new(account, holding));
        }

        let snapshots = snapshots
            .into_iter()
            .map(|(date, positions)| Snapshot::new(date, positions))
            .collect();
        Ledger::new(accounts, snapshots).map_err(|error| StoreError::Corrupt(error.to_string()))
    }

    /// 用给定的账本整体替换本机账本，在一个事务里完成。
    pub fn replace_ledger(&mut self, ledger: &Ledger) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        write_ledger(&transaction, ledger)?;
        transaction.commit()?;
        Ok(())
    }

    /// 清空账本和全部工具数据，在一个事务里完成。设置、行情缓存和通知不动。
    pub fn clear_ledger_and_tools(&mut self) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        write_ledger(&transaction, &Ledger::default())?;
        transaction.execute("DELETE FROM tool_item", [])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.read_value("setting", key)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.write_value("setting", key, value)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.read_value("meta", key)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.write_value("meta", key, value)
    }

    fn read_value(&self, table: &str, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT value FROM {table} WHERE key = ?1"),
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn write_value(&self, table: &str, key: &str, value: &str) -> Result<(), StoreError> {
        self.connection.execute(
            &format!("INSERT INTO {table} (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value"),
            params![key, value],
        )?;
        Ok(())
    }

    /// 把整个数据库一致地复制到 `destination`（文件必须不存在）。
    pub fn backup_to(&self, destination: &Path) -> Result<(), StoreError> {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        self.connection
            .execute("VACUUM INTO ?1", [destination.to_string_lossy().as_ref()])?;
        Ok(())
    }

    /// 在替换账本之前保留一份副本，只留最近 `keep` 份。返回新副本的路径。
    pub fn rotate_backup(&self, directory: &Path, keep: usize) -> Result<PathBuf, StoreError> {
        fs::create_dir_all(directory)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let backups = |directory: &Path| -> Result<Vec<PathBuf>, StoreError> {
            Ok(fs::read_dir(directory)?
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            name.starts_with(BACKUP_PREFIX) && name.ends_with(BACKUP_SUFFIX)
                        })
                })
                .collect())
        };
        // 同一秒里接着已用过的最大序号往下编：清理掉的旧名字不能再用，否则新副本会排在最前被删。
        let used = backups(directory)?
            .iter()
            .map(|path| backup_order(path))
            .filter(|(existing, _)| *existing == stamp)
            .map(|(_, counter)| counter)
            .max();
        let name = match used {
            None => format!("{BACKUP_PREFIX}{stamp}{BACKUP_SUFFIX}"),
            Some(counter) => format!("{BACKUP_PREFIX}{stamp}-{}{BACKUP_SUFFIX}", counter + 1),
        };
        let path = directory.join(name);
        self.backup_to(&path)?;

        let mut backups = backups(directory)?;
        // 同一秒里的第二份叫 `…-1.db`，按字符串排会排到 `….db` 前面；按（时间，序号）排。
        backups.sort_by_cached_key(|path| backup_order(path));
        let excess = backups.len().saturating_sub(keep);
        for old in backups.into_iter().take(excess) {
            fs::remove_file(old)?;
        }
        Ok(path)
    }
}

/// 副本文件名里的（时间戳，同一秒内的序号）。
fn backup_order(path: &Path) -> (String, u32) {
    let stem = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(BACKUP_PREFIX))
        .and_then(|name| name.strip_suffix(BACKUP_SUFFIX))
        .unwrap_or_default();
    match stem.rsplit_once('-') {
        // 时间戳本身是 `日期-时分秒`，再多一段才是序号。
        Some((stamp, counter)) if stamp.contains('-') => {
            (stamp.to_owned(), counter.parse().unwrap_or(0))
        }
        _ => (stem.to_owned(), 0),
    }
}

fn write_ledger(
    transaction: &rusqlite::Transaction<'_>,
    ledger: &Ledger,
) -> Result<(), StoreError> {
    transaction.execute_batch("DELETE FROM holding; DELETE FROM snapshot; DELETE FROM account;")?;

    for (order, account) in ledger.accounts().iter().enumerate() {
        transaction.execute(
            "INSERT INTO account (name, kind, region, sort_order) VALUES (?1, ?2, ?3, ?4)",
            params![
                account.name(),
                account.kind().code(),
                account.region().code(),
                order as i64
            ],
        )?;
    }
    for snapshot in ledger.snapshots() {
        transaction.execute(
            "INSERT INTO snapshot (date) VALUES (?1)",
            params![snapshot.date().to_string()],
        )?;
        let snapshot_id = transaction.last_insert_rowid();
        for position in snapshot.positions() {
            let row = rows::to_row(position.holding());
            transaction.execute(
                "INSERT INTO holding
                    (snapshot_id, account_id, kind, unit, label, quantity, cost, unit_cost,
                     cost_currency, start_date, maturity_date, apr, nav, nav_date)
                 VALUES (?1, (SELECT id FROM account WHERE name = ?2),
                         ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    snapshot_id,
                    position.account(),
                    row.kind,
                    row.unit,
                    row.label,
                    row.quantity,
                    row.cost,
                    row.unit_cost,
                    row.cost_currency,
                    row.start_date,
                    row.maturity_date,
                    row.apr,
                    row.nav,
                    row.nav_date,
                ],
            )?;
        }
    }
    Ok(())
}

fn static_kind(kind: &str) -> Result<&'static str, StoreError> {
    [
        "fiat",
        "crypto",
        "gold",
        "gold_bar",
        "stock",
        "fund",
        "term_deposit",
    ]
    .into_iter()
    .find(|known| *known == kind)
    .ok_or_else(|| {
        StoreError::Corrupt(
            t!(
                "store.unreadable",
                what = t!("store.field.holding_kind"),
                value = kind
            )
            .into_owned(),
        )
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    #[test]
    fn backups_sort_by_time_then_sequence() {
        let mut names: Vec<PathBuf> = [
            "yian-20261206-101010-10.db",
            "yian-20261206-101010.db",
            "yian-20261206-101011.db",
            "yian-20261206-101010-2.db",
            "yian-20261206-101010-1.db",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        names.sort_by_cached_key(|path| super::backup_order(path));
        let names: Vec<_> = names.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "yian-20261206-101010.db",
                "yian-20261206-101010-1.db",
                "yian-20261206-101010-2.db",
                "yian-20261206-101010-10.db",
                "yian-20261206-101011.db",
            ]
        );
    }
}
