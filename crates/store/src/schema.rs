use rusqlite::Connection;

use crate::StoreError;

/// 数据库结构的版本，记在 `user_version` 里。结构变了就加一；不做迁移，
/// 旧版本的数据库由 [`crate::Store::open`] 移到一旁，再从备份导入。
pub const LATEST_VERSION: i32 = 10;

/// 全部表。金额和数量一律存十进制字符串，日期存 `YYYY-MM-DD`。
const SCHEMA: &str = "
    -- 账本：账户、快照、每期每个账户的持仓。
    CREATE TABLE account (
        id         INTEGER PRIMARY KEY,
        name       TEXT NOT NULL UNIQUE,
        kind       TEXT NOT NULL,
        region     TEXT NOT NULL,
        sort_order INTEGER NOT NULL
    );
    CREATE TABLE snapshot (
        id   INTEGER PRIMARY KEY,
        date TEXT NOT NULL UNIQUE
    );
    -- 每种持仓用到的列见 rows.rs；用不到的列为空。
    CREATE TABLE holding (
        id            INTEGER PRIMARY KEY,
        snapshot_id   INTEGER NOT NULL REFERENCES snapshot(id) ON DELETE CASCADE,
        account_id    INTEGER NOT NULL REFERENCES account(id),
        kind          TEXT NOT NULL,
        unit          TEXT,
        label         TEXT,
        quantity      TEXT NOT NULL,
        cost          TEXT,
        unit_cost     TEXT,
        cost_currency TEXT,
        start_date    TEXT,
        maturity_date TEXT,
        apr           TEXT,
        nav           TEXT,
        nav_date      TEXT
    );
    CREATE INDEX holding_snapshot ON holding(snapshot_id);

    CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE meta    (key TEXT PRIMARY KEY, value TEXT NOT NULL);

    -- 行情缓存。丢掉这几张表不影响账本，只是需要重新取价。
    CREATE TABLE bar (
        symbol TEXT NOT NULL,
        date   TEXT NOT NULL,
        open   TEXT NOT NULL,
        high   TEXT NOT NULL,
        low    TEXT NOT NULL,
        close  TEXT NOT NULL,
        PRIMARY KEY (symbol, date)
    );
    CREATE TABLE price_quote (
        symbol TEXT PRIMARY KEY,
        price  TEXT NOT NULL,
        as_of  INTEGER NOT NULL
    );
    -- 每个品种已取过的日期范围；日线和分红拆股一起取。
    CREATE TABLE coverage (
        symbol     TEXT PRIMARY KEY,
        currency   TEXT NOT NULL,
        from_date  TEXT NOT NULL,
        to_date    TEXT NOT NULL,
        fetched_at INTEGER NOT NULL
    );
    CREATE TABLE corporate_event (
        symbol      TEXT NOT NULL,
        date        TEXT NOT NULL,
        kind        TEXT NOT NULL,
        amount      TEXT NOT NULL,
        denominator TEXT,
        PRIMARY KEY (symbol, date, kind)
    );

    -- 工具数据：每条是一段 JSON，结构由 tools crate 定义。条目之间按 id 引用。
    CREATE TABLE tool_item (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        tool    TEXT NOT NULL,
        payload TEXT NOT NULL
    );
    CREATE INDEX tool_item_tool ON tool_item (tool);

    -- 通知：由到期事项派生，落库后只增不删。
    CREATE TABLE notice (
        key      TEXT PRIMARY KEY,
        kind     TEXT NOT NULL,
        source   TEXT NOT NULL,
        title    TEXT NOT NULL,
        amount   TEXT,
        currency TEXT,
        due      TEXT NOT NULL,
        created  TEXT NOT NULL,
        resolved TEXT,
        orphaned INTEGER NOT NULL DEFAULT 0
    );
";

/// 数据库的版本：0 表示新建的空库。
pub(crate) fn version(connection: &Connection) -> Result<i32, StoreError> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// 空库建表；已是当前版本什么都不做。
pub(crate) fn create(connection: &mut Connection) -> Result<(), StoreError> {
    match version(connection)? {
        LATEST_VERSION => Ok(()),
        0 => {
            let transaction = connection.transaction()?;
            transaction.execute_batch(SCHEMA)?;
            transaction.pragma_update(None, "user_version", LATEST_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        found if found > LATEST_VERSION => Err(StoreError::TooNew {
            found,
            supported: LATEST_VERSION,
        }),
        found => Err(StoreError::TooOld { found }),
    }
}
