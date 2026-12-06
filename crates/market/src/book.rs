use std::collections::HashMap;

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Utc};
use rust_decimal::Decimal;

use crate::{Bar, Quote, Series};

/// 非交易日往前最多找多少天的收盘价（覆盖长假）。
pub const MAX_FALLBACK_DAYS: i64 = 14;

/// 一个价格，以及它实际来自哪一天。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Price {
    pub value: Decimal,
    pub date: NaiveDate,
}

/// 内存里的行情簿，估值只读它。
#[derive(Clone, Debug, Default)]
pub struct PriceBook {
    series: HashMap<String, Series>,
    crypto_open: HashMap<String, Quote>,
}

impl PriceBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// 并入一个品种的行情：日线按日期合并（新的覆盖旧的），报价取较新的。
    pub fn insert(&mut self, incoming: Series) {
        match self.series.get_mut(&incoming.symbol) {
            None => {
                self.series.insert(incoming.symbol.clone(), incoming);
            }
            Some(existing) => {
                let mut by_date: std::collections::BTreeMap<NaiveDate, Bar> =
                    existing.bars.drain(..).map(|bar| (bar.date, bar)).collect();
                by_date.extend(incoming.bars.into_iter().map(|bar| (bar.date, bar)));
                existing.bars = by_date.into_values().collect();
                for event in incoming.events {
                    existing.events.retain(|old| !old.same_as(&event));
                    existing.events.push(event);
                }
                existing.events.sort_by_key(crate::CorporateEvent::date);
                if !incoming.currency.is_empty() {
                    existing.currency = incoming.currency;
                }
                if incoming
                    .quote
                    .zip(existing.quote)
                    .is_none_or(|(new, old)| new.as_of >= old.as_of)
                {
                    existing.quote = incoming.quote.or(existing.quote);
                }
            }
        }
    }

    pub fn series(&self, symbol: &str) -> Option<&Series> {
        self.series.get(symbol)
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// `date` 当天的收盘价；那天没有交易就取之前最近一个交易日，最多回退 14 天。
    pub fn close_on(&self, symbol: &str, date: NaiveDate) -> Option<Price> {
        let bars = &self.series.get(symbol)?.bars;
        let earliest = date - Duration::days(MAX_FALLBACK_DAYS);
        let end = bars.partition_point(|bar| bar.date <= date);
        let bar = bars[..end].last()?;
        (bar.date >= earliest).then_some(Price {
            value: bar.close,
            date: bar.date,
        })
    }

    /// 最新价：优先用实时报价，没有就用最近一根日线。
    pub fn latest(&self, symbol: &str) -> Option<Price> {
        let series = self.series.get(symbol)?;
        if let Some(quote) = series.quote {
            return Some(Price {
                value: quote.price,
                date: quote.as_of.date_naive(),
            });
        }
        series.bars.last().map(|bar| Price {
            value: bar.close,
            date: bar.date,
        })
    }

    /// 只在同一本地自然日内复用加密货币日初价格。
    pub fn crypto_open(&self, symbol: &str, start: DateTime<Utc>) -> Option<Decimal> {
        let open = self.crypto_open.get(symbol)?;
        (open.as_of == start).then_some(open.price)
    }

    pub fn insert_crypto_open(&mut self, symbol: String, open: Quote) {
        self.crypto_open.insert(symbol, open);
    }

    pub fn change_reference(&self, symbol: &str) -> Option<Decimal> {
        self.change_reference_at(symbol, Local::now())
    }

    fn change_reference_at<Tz: TimeZone>(
        &self,
        symbol: &str,
        now: DateTime<Tz>,
    ) -> Option<Decimal> {
        if is_crypto_symbol(symbol) {
            let start = day_start(now)?;
            // 日线日期遵循数据源时区，无法用它确认最新价是否来自本地今天。
            let quote = self.series.get(symbol)?.quote?;
            if quote.as_of < start {
                return None;
            }
            return self.crypto_open(symbol, start);
        }
        self.previous_close(symbol)
    }

    pub(crate) fn previous_close(&self, symbol: &str) -> Option<Decimal> {
        let latest = self.latest(symbol)?;
        let bars = &self.series.get(symbol)?.bars;
        bars.iter()
            .rev()
            .find(|bar| bar.date < latest.date)
            .map(|bar| bar.close)
    }

    /// 加密货币相对本地日初价，其他品种相对上一交易日收盘价。
    pub fn change_percent(&self, symbol: &str) -> Option<Decimal> {
        let latest = self.latest(symbol)?;
        let reference = self.change_reference(symbol)?;
        (!reference.is_zero())
            .then(|| (latest.value - reference) / reference * Decimal::ONE_HUNDRED)
    }
}

pub(crate) fn is_crypto_symbol(symbol: &str) -> bool {
    symbol
        .strip_suffix("-USD")
        .and_then(ledger::Crypto::from_code)
        .is_some_and(|crypto| crypto != ledger::Crypto::Usdg)
}

/// 转为 UTC，分钟行情用 UTC 时间戳定位。时钟在午夜跳进时取当天第一个有效分钟。
pub fn day_start<Tz: TimeZone>(now: DateTime<Tz>) -> Option<DateTime<Utc>> {
    let midnight = now.date_naive().and_hms_opt(0, 0, 0)?;
    (0..1440).find_map(|minute| {
        now.timezone()
            .from_local_datetime(&(midnight + Duration::minutes(minute)))
            .earliest()
            .map(|start| start.to_utc())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn crypto_uses_only_the_current_local_days_open_and_quote() {
        let zone = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = zone.with_ymd_and_hms(2026, 12, 5, 10, 30, 0).unwrap();
        let start = Utc.with_ymd_and_hms(2026, 12, 4, 16, 0, 0).unwrap();
        assert_eq!(day_start(now), Some(start));

        let mut book = PriceBook::new();
        let symbol = "BTC-USD";
        let mut series = Series {
            symbol: symbol.to_owned(),
            currency: "USD".to_owned(),
            bars: Vec::new(),
            events: Vec::new(),
            quote: Some(Quote {
                price: Decimal::new(110, 0),
                as_of: start - Duration::seconds(1),
            }),
        };
        book.insert(series.clone());
        book.insert_crypto_open(
            symbol.to_owned(),
            Quote {
                price: Decimal::new(100, 0),
                as_of: start,
            },
        );
        assert_eq!(book.change_reference_at(symbol, now), None);

        series.quote.as_mut().unwrap().as_of = now.to_utc();
        book.insert(series);
        assert_eq!(
            book.change_reference_at(symbol, now),
            Some(Decimal::new(100, 0))
        );
        assert_eq!(
            book.change_reference_at(symbol, now + Duration::days(1)),
            None
        );
    }

    #[test]
    fn local_midnight_can_fall_on_a_fractional_utc_hour() {
        let zone = FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
        let now = zone.with_ymd_and_hms(2026, 12, 6, 0, 5, 0).unwrap();
        assert_eq!(
            day_start(now),
            Some(Utc.with_ymd_and_hms(2026, 12, 5, 18, 15, 0).unwrap())
        );
    }
}
