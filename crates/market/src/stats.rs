//! 单个品种的行情摘要：现价、涨跌、当日开高低、区间与 52 周高低，以及分红和拆股。

use chrono::Duration;
use rust_decimal::Decimal;

use chrono::NaiveDate;

use crate::{Bar, CorporateEvent, PriceBook};

/// 图表的时间跨度。日线数据，所以最短一周。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    Week,
    #[default]
    Month,
    Quarter,
    HalfYear,
    Year,
    FiveYears,
}

impl Span {
    pub const ALL: [Span; 6] = [
        Self::Week,
        Self::Month,
        Self::Quarter,
        Self::HalfYear,
        Self::Year,
        Self::FiveYears,
    ];

    /// 稳定标识，界面拿它做元素 id 和翻译键。
    pub fn code(self) -> &'static str {
        match self {
            Self::Week => "1w",
            Self::Month => "1m",
            Self::Quarter => "3m",
            Self::HalfYear => "6m",
            Self::Year => "1y",
            Self::FiveYears => "5y",
        }
    }

    pub fn days(self) -> i64 {
        match self {
            Self::Week => 7,
            Self::Month => 30,
            Self::Quarter => 91,
            Self::HalfYear => 182,
            Self::Year => 365,
            Self::FiveYears => 1826,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub price: Decimal,
    /// 报价对应的日期。
    pub price_date: chrono::NaiveDate,
    pub previous_close: Option<Decimal>,
    pub change: Option<Decimal>,
    pub change_percent: Option<Decimal>,
    /// 最近一根日线的开、高、低。
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    /// 所选跨度内的高低，以及跨度内的涨跌百分比。
    pub span_high: Decimal,
    pub span_low: Decimal,
    pub span_change_percent: Option<Decimal>,
    /// 近 52 周高低。缓存里不足一年的数据时，是已有数据里的高低。
    pub year_high: Decimal,
    pub year_low: Decimal,
}

/// 跨度内的日线，按日期升序。以最近一根日线为终点往前数。
pub fn bars_in(book: &PriceBook, symbol: &str, span: Span) -> Vec<Bar> {
    let Some(series) = book.series(symbol) else {
        return Vec::new();
    };
    let Some(last) = series.bars.last() else {
        return Vec::new();
    };
    let cutoff = last.date - Duration::days(span.days());
    series
        .bars
        .iter()
        .filter(|bar| bar.date >= cutoff)
        .cloned()
        .collect()
}

pub fn stats(book: &PriceBook, symbol: &str, span: Span) -> Option<Stats> {
    let series = book.series(symbol)?;
    let last = series.bars.last()?;
    let latest = book.latest(symbol)?;
    let previous_close = book.previous_close(symbol);
    let reference = book.change_reference(symbol);
    let change = reference.map(|reference| latest.value - reference);
    let change_percent = reference
        .filter(|reference| !reference.is_zero())
        .zip(change)
        .map(|(reference, change)| change / reference * Decimal::ONE_HUNDRED);

    let shown = bars_in(book, symbol, span);
    let extremes = |bars: &[Bar]| {
        let high = bars
            .iter()
            .map(|bar| bar.high)
            .max()
            .unwrap_or(latest.value);
        let low = bars.iter().map(|bar| bar.low).min().unwrap_or(latest.value);
        (high.max(latest.value), low.min(latest.value))
    };
    let (span_high, span_low) = extremes(&shown);
    let year_cutoff = last.date - Duration::days(365);
    let year: Vec<Bar> = series
        .bars
        .iter()
        .filter(|bar| bar.date >= year_cutoff)
        .cloned()
        .collect();
    let (year_high, year_low) = extremes(&year);

    // 跨度起点：跨度开始之前最近的一根收盘；没有就取跨度内第一根。
    let cutoff = last.date - Duration::days(span.days());
    let base = series
        .bars
        .iter()
        .rev()
        .find(|bar| bar.date <= cutoff)
        .or_else(|| shown.first())
        .map(|bar| bar.close)
        .filter(|close| !close.is_zero());
    let span_change_percent = base.map(|base| (latest.value - base) / base * Decimal::ONE_HUNDRED);

    Some(Stats {
        price: latest.value,
        price_date: latest.date,
        previous_close,
        change,
        change_percent,
        open: last.open,
        high: last.high,
        low: last.low,
        span_high,
        span_low,
        span_change_percent,
        year_high,
        year_low,
    })
}

/// 近 12 个月的分红。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DividendSummary {
    /// 近 365 天（含今天）每股分红之和，币种同行情。
    pub trailing: Decimal,
    /// 近 365 天分红的次数。
    pub count: usize,
    /// 近 12 个月股息率（百分比）：每股分红之和 ÷ 最新价。
    pub yield_percent: Option<Decimal>,
    /// 最近一次分红：除权日和每股金额。
    pub last: (NaiveDate, Decimal),
}

/// 截至 `today` 的分红摘要。缓存里从来没有分红时为 `None`。
pub fn dividend_summary(
    book: &PriceBook,
    symbol: &str,
    today: NaiveDate,
) -> Option<DividendSummary> {
    let dividends: Vec<(NaiveDate, Decimal)> = book
        .series(symbol)?
        .events
        .iter()
        .filter_map(|event| match *event {
            CorporateEvent::Dividend { date, amount } if date <= today => Some((date, amount)),
            _ => None,
        })
        .collect();
    let last = *dividends.last()?;
    let since = today - Duration::days(365);
    let recent: Vec<Decimal> = dividends
        .iter()
        .filter(|(date, _)| *date > since)
        .map(|(_, amount)| *amount)
        .collect();
    let trailing: Decimal = recent.iter().sum();
    let yield_percent = book
        .latest(symbol)
        .map(|price| price.value)
        .filter(|price| *price > Decimal::ZERO && !trailing.is_zero())
        .map(|price| trailing / price * Decimal::ONE_HUNDRED);
    Some(DividendSummary {
        trailing,
        count: recent.len(),
        yield_percent,
        last,
    })
}

/// `after` 之后（不含当天）的拆股，按日期升序。
pub fn splits_after(book: &PriceBook, symbol: &str, after: NaiveDate) -> Vec<CorporateEvent> {
    book.series(symbol)
        .map(|series| {
            series
                .events
                .iter()
                .filter(|event| {
                    matches!(event, CorporateEvent::Split { .. }) && event.date() > after
                })
                .copied()
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::Series;

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn book() -> PriceBook {
        let start: NaiveDate = "2026-01-01".parse().unwrap();
        let bars = (0..300)
            .map(|day| {
                let close = Decimal::from(100 + day);
                Bar {
                    date: start + Duration::days(day),
                    open: close - Decimal::ONE,
                    high: close + Decimal::from(2),
                    low: close - Decimal::from(2),
                    close,
                }
            })
            .collect();
        let mut book = PriceBook::new();
        book.insert(Series {
            symbol: "X".to_owned(),
            currency: "USD".to_owned(),
            bars,
            events: Vec::new(),
            quote: None,
        });
        book
    }

    #[test]
    fn change_is_against_the_previous_close() {
        let stats = stats(&book(), "X", Span::Month).unwrap();
        assert_eq!(stats.price, dec("399"));
        assert_eq!(stats.previous_close, Some(dec("398")));
        assert_eq!(stats.change, Some(dec("1")));
        assert_eq!(stats.change_percent.unwrap().round_dp(4), dec("0.2513"));
        assert_eq!(
            (stats.open, stats.high, stats.low),
            (dec("398"), dec("401"), dec("397"))
        );
    }

    #[test]
    fn spans_are_counted_back_from_the_latest_bar() {
        let book = book();
        assert_eq!(bars_in(&book, "X", Span::Week).len(), 8);
        let stats = stats(&book, "X", Span::Week).unwrap();
        // 7 天前（含）那根收盘 392，现价 399。
        assert_eq!(stats.span_change_percent.unwrap().round_dp(3), dec("1.786"));
        assert_eq!(stats.span_low, dec("390"));
        assert_eq!(stats.span_high, dec("401"));
    }

    #[test]
    fn the_52_week_range_uses_only_the_last_year_of_bars() {
        let stats = stats(&book(), "X", Span::Week).unwrap();
        assert_eq!(stats.year_high, dec("401"));
        // 300 天的数据不足一年，低点是最早那根。
        assert_eq!(stats.year_low, dec("98"));
    }

    #[test]
    fn an_unknown_symbol_has_no_stats() {
        assert!(stats(&book(), "NOPE", Span::Month).is_none());
        assert!(bars_in(&book(), "NOPE", Span::Month).is_empty());
    }

    #[test]
    fn dividends_sum_over_the_last_year_and_give_a_yield() {
        let mut book = book();
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        let dividend = |date: &str, amount: &str| CorporateEvent::Dividend {
            date: day(date),
            amount: dec(amount),
        };
        book.insert(Series {
            symbol: "X".to_owned(),
            currency: "USD".to_owned(),
            bars: Vec::new(),
            quote: None,
            events: vec![
                dividend("2025-03-01", "9"),
                dividend("2025-12-10", "1"),
                dividend("2026-06-10", "1.5"),
                CorporateEvent::Split {
                    date: day("2026-08-01"),
                    numerator: dec("4"),
                    denominator: dec("1"),
                },
                // 还没到除权日的不算。
                dividend("2026-12-20", "2"),
            ],
        });
        let summary = dividend_summary(&book, "X", day("2026-12-06")).unwrap();
        assert_eq!(summary.trailing, dec("2.5"));
        assert_eq!(summary.count, 2);
        assert_eq!(summary.last, (day("2026-06-10"), dec("1.5")));
        // 最新价 399。
        assert_eq!(summary.yield_percent.unwrap().round_dp(4), dec("0.6266"));
        assert_eq!(splits_after(&book, "X", day("2026-07-31")).len(), 1);
        assert!(splits_after(&book, "X", day("2026-08-01")).is_empty());
        assert_eq!(dividend_summary(&book, "Y", day("2026-12-06")), None);
    }
}
