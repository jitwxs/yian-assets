use rusqlite::Connection;

use crate::StoreError;

/// 每一项是从上一个版本升级到它的脚本。数据库的 `user_version` 记录已执行到哪一项。
const MIGRATIONS: &[&str] = &[
    // 1：账本、设置、元数据。金额和数量一律存十进制字符串。
    "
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
    CREATE TABLE holding (
        id              INTEGER PRIMARY KEY,
        snapshot_id     INTEGER NOT NULL REFERENCES snapshot(id) ON DELETE CASCADE,
        account_id      INTEGER NOT NULL REFERENCES account(id),
        kind            TEXT NOT NULL,
        unit            TEXT,
        quantity        TEXT NOT NULL,
        cost            TEXT,
        cost_currency   TEXT,
        label           TEXT,
        maturity_date   TEXT,
        purchase_date   TEXT,
        apr             TEXT,
        expected_return TEXT
    );
    CREATE INDEX holding_snapshot ON holding(snapshot_id);
    CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE meta    (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    ",
    // 2：行情缓存。丢掉这几张表不影响账本，只是需要重新取价。
    "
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
        symbol     TEXT PRIMARY KEY,
        price      TEXT NOT NULL,
        as_of      INTEGER NOT NULL
    );
    CREATE TABLE coverage (
        symbol     TEXT PRIMARY KEY,
        currency   TEXT NOT NULL,
        from_date  TEXT NOT NULL,
        to_date    TEXT NOT NULL,
        fetched_at INTEGER NOT NULL
    );
    ",
    // 3：工具数据。与账本分开，不进账本备份；payload 由各工具自己定义。
    "
    CREATE TABLE tool_item (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        tool    TEXT NOT NULL,
        payload TEXT NOT NULL
    );
    CREATE INDEX tool_item_tool ON tool_item (tool);
    ",
    // 4：国内基金的净值和净值日期。
    "
    ALTER TABLE holding ADD COLUMN nav TEXT;
    ALTER TABLE holding ADD COLUMN nav_date TEXT;
    ",
    // 5：通知。由到期事项派生，落库后只增不删，不进备份。
    "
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
    ",
    // 6：加密货币的每枚成本价。旧记录继续使用原来的总成本。
    "ALTER TABLE holding ADD COLUMN crypto_unit_cost TEXT;",
    // 7：工具数据格式升级时，旧条目移到这里保留，不直接删掉。
    "
    CREATE TABLE tool_item_archive (
        id       INTEGER PRIMARY KEY,
        schema   INTEGER,
        tool     TEXT NOT NULL,
        payload  TEXT NOT NULL,
        archived TEXT NOT NULL
    );
    ",
    // 8：定期收益改为由年化和起止日期计算。只填了到期总收益的，有开始日就换算成年化
    // （保留 4 位小数，和 `ledger::holding::apr_for_return` 一致），然后去掉这一列。
    "
    UPDATE holding
       SET apr = rtrim(rtrim(printf('%.4f',
                 CAST(expected_return AS REAL) * 36500.0
                 / (CAST(quantity AS REAL)
                    * (julianday(maturity_date) - julianday(purchase_date)))), '0'), '.')
     WHERE kind = 'term_deposit'
       AND apr IS NULL
       AND expected_return IS NOT NULL
       AND purchase_date IS NOT NULL
       AND julianday(maturity_date) > julianday(purchase_date)
       AND CAST(quantity AS REAL) > 0;
    ALTER TABLE holding DROP COLUMN expected_return;
    ",
    // 9：分红和拆股。旧的缓存范围没带这些，标为 0，下次取价时整段重取一次。
    "
    CREATE TABLE corporate_event (
        symbol      TEXT NOT NULL,
        date        TEXT NOT NULL,
        kind        TEXT NOT NULL,
        amount      TEXT NOT NULL,
        denominator TEXT,
        PRIMARY KEY (symbol, date, kind)
    );
    ALTER TABLE coverage ADD COLUMN events INTEGER NOT NULL DEFAULT 0;
    ",
];

pub const LATEST_VERSION: i32 = MIGRATIONS.len() as i32;

pub(crate) fn migrate(connection: &mut Connection) -> Result<(), StoreError> {
    let current: i32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > LATEST_VERSION {
        return Err(StoreError::TooNew {
            found: current,
            supported: LATEST_VERSION,
        });
    }
    for (index, script) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(script)?;
        transaction.pragma_update(None, "user_version", index as i32 + 1)?;
        transaction.commit()?;
    }
    Ok(())
}
