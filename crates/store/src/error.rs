use rust_i18n::t;
use std::fmt;

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// 数据库里的内容读不回合法的账本。
    Corrupt(String),
    /// 数据库来自更新版本的应用。
    TooNew {
        found: i32,
        supported: i32,
    },
    /// 不是本版本能导入的备份文件。
    UnsupportedBackup(String),
    /// 数据库来自旧版本的应用。旧结构不再读取，需要从备份导入。
    TooOld {
        found: i32,
    },
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => formatter.write_str(&t!("store.sqlite", error = error)),
            Self::Io(error) => formatter.write_str(&t!("store.io", error = error)),
            Self::Corrupt(reason) => formatter.write_str(&t!("store.corrupt", reason = reason)),
            Self::TooNew { found, supported } => {
                formatter.write_str(&t!("store.too_new", found = found, supported = supported))
            }
            Self::UnsupportedBackup(reason) => formatter.write_str(reason),
            Self::TooOld { found } => formatter.write_str(&t!("store.too_old", found = found)),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
