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
    /// 工具数据来自更新版本的应用。
    ToolsTooNew {
        found: i32,
        supported: i32,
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
            Self::ToolsTooNew { found, supported } => formatter.write_str(&t!(
                "store.tools_too_new",
                found = found,
                supported = supported
            )),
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
