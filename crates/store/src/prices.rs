//! 行情缓存：日线、最新报价和已经取过的范围。

use rust_i18n::t;
use std::collections::HashMap;

use chrono::{DateTime, NaiveDate};
use market::{Bar, Cached, CorporateEvent, PriceBook, Quote, Series};
use rusqlite::params;

use crate::{Store, StoreError};

fn corrupt(what: &str, value: &str) -> StoreError {
    StoreError::Corrupt(t!("store.unreadable_cache", what = what, value = value).into_owned())
}

fn decimal(what: &str, value: &str) -> Result<rust_decimal::Decimal, StoreError> {
    value.parse().map_err(|_| corrupt(what, value))
}

fn date(what: &str, value: &str) -> Result<NaiveDate, StoreError> {
    value.parse().map_err(|_| corrupt(what, value))
}

impl Store {
    /// 存下取到的行情，并记下 `from..=to` 这段已经取过。
    ///
    /// 新范围与已有范围相接或重叠就合并成一段；中间有空档就只保留新的，
    /// 这样记录的范围里一定没有没取过的日子。
    pub fn put_series(
        &mut self,
        series: &Series,
        from: NaiveDate,
        to: NaiveDate,
        fetched_at: DateTime<chrono::Utc>,
    ) -> Result<(), StoreError> {
        self.put_many(&[(series, from, to)], fetched_at)
    }

    /// 同 [`Store::put_series`]，一批行情在一个事务里写完，比逐个写快得多。
    pub fn put_many(
        &mut self,
        batch: &[(&Series, NaiveDate, NaiveDate)],
        fetched_at: DateTime<chrono::Utc>,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        for &(series, from, to) in batch {
            put_one(&transaction, series, from, to, fetched_at)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// 每个品种已经取过哪一段、什么时候取的。
    pub fn price_coverage(&self) -> Result<HashMap<String, Cached>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT symbol, from_date, to_date, fetched_at, events FROM coverage")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?;
        let mut coverage = HashMap::new();
        for row in rows {
            let (symbol, from, to, fetched_at, events) = row?;
            let fetched_at = DateTime::from_timestamp(fetched_at, 0)
                .ok_or_else(|| corrupt(&t!("store.field.fetched_at"), &fetched_at.to_string()))?;
            coverage.insert(
                symbol,
                Cached {
                    from: date(&t!("store.field.from"), &from)?,
                    to: date(&t!("store.field.to"), &to)?,
                    fetched_at,
                    events,
                },
            );
        }
        Ok(coverage)
    }

    /// 读出全部缓存的行情。
    pub fn load_price_book(&self) -> Result<PriceBook, StoreError> {
        let mut series: HashMap<String, Series> = HashMap::new();

        let mut statement = self
            .connection
            .prepare("SELECT symbol, currency FROM coverage")?;
        for row in statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (symbol, currency) = row?;
            series.insert(
                symbol.clone(),
                Series {
                    symbol,
                    currency,
                    bars: Vec::new(),
                    events: Vec::new(),
                    quote: None,
                },
            );
        }

        let mut statement = self.connection.prepare(
            "SELECT symbol, date, open, high, low, close FROM bar ORDER BY symbol, date",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        for row in rows {
            let (symbol, day, open, high, low, close) = row?;
            let Some(entry) = series.get_mut(&symbol) else {
                continue;
            };
            entry.bars.push(Bar {
                date: date(&t!("store.field.date"), &day)?,
                open: decimal(&t!("store.field.open"), &open)?,
                high: decimal(&t!("store.field.high"), &high)?,
                low: decimal(&t!("store.field.low"), &low)?,
                close: decimal(&t!("store.field.close"), &close)?,
            });
        }

        let mut statement = self
            .connection
            .prepare("SELECT symbol, price, as_of FROM price_quote")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (symbol, price, as_of) = row?;
            let Some(entry) = series.get_mut(&symbol) else {
                continue;
            };
            entry.quote = Some(Quote {
                price: decimal(&t!("store.field.quote"), &price)?,
                as_of: DateTime::from_timestamp(as_of, 0)
                    .ok_or_else(|| corrupt(&t!("store.field.quote_time"), &as_of.to_string()))?,
            });
        }

        let mut statement = self.connection.prepare(
            "SELECT symbol, date, kind, amount, denominator FROM corporate_event ORDER BY symbol, date",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        for row in rows {
            let (symbol, day, kind, amount, denominator) = row?;
            let Some(entry) = series.get_mut(&symbol) else {
                continue;
            };
            let date = date(&t!("store.field.ex_date"), &day)?;
            entry.events.push(match (kind.as_str(), denominator) {
                ("dividend", _) => CorporateEvent::Dividend {
                    date,
                    amount: decimal(&t!("store.field.dividend"), &amount)?,
                },
                ("split", Some(denominator)) => CorporateEvent::Split {
                    date,
                    numerator: decimal(&t!("store.field.split_ratio"), &amount)?,
                    denominator: decimal(&t!("store.field.split_ratio"), &denominator)?,
                },
                _ => return Err(corrupt(&t!("store.field.corporate_event"), &kind)),
            });
        }

        let mut book = PriceBook::new();
        for item in series.into_values() {
            book.insert(item);
        }
        Ok(book)
    }

    /// 清掉全部行情缓存，不影响账本。
    pub fn clear_prices(&mut self) -> Result<(), StoreError> {
        self.connection
            .execute_batch("DELETE FROM bar; DELETE FROM price_quote; DELETE FROM coverage; DELETE FROM corporate_event;")?;
        Ok(())
    }
}

fn put_one(
    transaction: &rusqlite::Transaction<'_>,
    series: &Series,
    from: NaiveDate,
    to: NaiveDate,
    fetched_at: DateTime<chrono::Utc>,
) -> Result<(), StoreError> {
    let mut insert_bar = transaction.prepare_cached(
            "INSERT INTO bar (symbol, date, open, high, low, close) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(symbol, date) DO UPDATE SET
                open = excluded.open, high = excluded.high, low = excluded.low, close = excluded.close",
        )?;
    for bar in &series.bars {
        insert_bar.execute(params![
            series.symbol,
            bar.date.to_string(),
            bar.open.to_string(),
            bar.high.to_string(),
            bar.low.to_string(),
            bar.close.to_string()
        ])?;
    }
    if let Some(quote) = &series.quote {
        transaction.execute(
            "INSERT INTO price_quote (symbol, price, as_of) VALUES (?1, ?2, ?3)
                 ON CONFLICT(symbol) DO UPDATE SET price = excluded.price, as_of = excluded.as_of",
            params![
                series.symbol,
                quote.price.to_string(),
                quote.as_of.timestamp()
            ],
        )?;
    }

    let mut insert_event = transaction.prepare_cached(
        "INSERT INTO corporate_event (symbol, date, kind, amount, denominator) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(symbol, date, kind) DO UPDATE SET
            amount = excluded.amount, denominator = excluded.denominator",
    )?;
    for event in &series.events {
        let (kind, amount, denominator) = match event {
            CorporateEvent::Dividend { amount, .. } => ("dividend", amount, None),
            CorporateEvent::Split {
                numerator,
                denominator,
                ..
            } => ("split", numerator, Some(denominator.to_string())),
        };
        insert_event.execute(params![
            series.symbol,
            event.date().to_string(),
            kind,
            amount.to_string(),
            denominator
        ])?;
    }

    let existing: Option<(String, String, bool)> = transaction
        .query_row(
            "SELECT from_date, to_date, events FROM coverage WHERE symbol = ?1",
            [&series.symbol],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .ok();
    // 这次的范围总是带着分红拆股取的；和旧范围合并时，旧的没带就只有完全覆盖才算齐。
    let (from, to, events) = match existing {
        Some((old_from, old_to, old_events)) => {
            let (old_from, old_to) = (
                date(&t!("store.field.from"), &old_from)?,
                date(&t!("store.field.to"), &old_to)?,
            );
            let touching = from <= old_to.succ_opt().unwrap_or(old_to)
                && old_from <= to.succ_opt().unwrap_or(to);
            if touching {
                let covers = from <= old_from && to >= old_to;
                (from.min(old_from), to.max(old_to), old_events || covers)
            } else {
                (from, to, true)
            }
        }
        None => (from, to, true),
    };
    transaction.execute(
            "INSERT INTO coverage (symbol, currency, from_date, to_date, fetched_at, events) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(symbol) DO UPDATE SET
                currency = excluded.currency, from_date = excluded.from_date,
                to_date = excluded.to_date, fetched_at = excluded.fetched_at, events = excluded.events",
            params![series.symbol, series.currency, from.to_string(), to.to_string(), fetched_at.timestamp(), events],
        )?;
    Ok(())
}
