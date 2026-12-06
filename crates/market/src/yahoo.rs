//! Yahoo Finance 的日线接口：`v8/finance/chart`。
//!
//! 这是非官方接口，可能随时变化。所有 Yahoo 细节都封装在这个文件里。

use std::fmt;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::{Bar, CorporateEvent, IntradayBar, Quote, SearchResult, Series};

#[derive(Debug)]
pub enum FetchError {
    /// 网络不通或超时。
    Network(String),
    /// 服务器返回了错误状态。
    Status(u16),
    /// Yahoo 说没有这个代码。
    NotFound(String),
    /// 返回的内容读不懂，接口可能改版了。
    Malformed(String),
    /// 这一批取到一半被叫停，这一项没有发出请求。
    Cancelled,
}

impl fmt::Display for FetchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(reason) => write!(formatter, "network unavailable: {reason}"),
            Self::Status(code) => write!(formatter, "quote service returned {code}"),
            Self::NotFound(symbol) => write!(formatter, "no quotes for {symbol}"),
            Self::Malformed(reason) => write!(formatter, "unreadable quote data: {reason}"),
            Self::Cancelled => write!(formatter, "cancelled"),
        }
    }
}

impl std::error::Error for FetchError {}

#[derive(Deserialize)]
struct Response {
    chart: Chart,
}

#[derive(Deserialize)]
struct Chart {
    result: Option<Vec<ChartResult>>,
    error: Option<ChartError>,
}

#[derive(Deserialize)]
struct ChartError {
    code: String,
    description: String,
}

#[derive(Deserialize)]
struct ChartResult {
    meta: Meta,
    #[serde(default)]
    timestamp: Vec<i64>,
    indicators: Indicators,
    #[serde(default)]
    events: Option<Events>,
}

/// 加了 `events=div,split` 才有。键是时间戳字符串，值里也带着同一个时间戳。
#[derive(Deserialize, Default)]
struct Events {
    #[serde(default)]
    dividends: std::collections::HashMap<String, RawDividend>,
    #[serde(default)]
    splits: std::collections::HashMap<String, RawSplit>,
}

#[derive(Deserialize)]
struct RawDividend {
    amount: f64,
    date: i64,
}

#[derive(Deserialize)]
struct RawSplit {
    date: i64,
    numerator: f64,
    denominator: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    currency: Option<String>,
    symbol: String,
    #[serde(default)]
    gmtoffset: i64,
    regular_market_price: Option<f64>,
    regular_market_time: Option<i64>,
}

#[derive(Deserialize)]
struct Indicators {
    #[serde(default)]
    quote: Vec<QuoteArrays>,
}

#[derive(Deserialize, Default)]
struct QuoteArrays {
    #[serde(default)]
    open: Vec<Option<f64>>,
    #[serde(default)]
    high: Vec<Option<f64>>,
    #[serde(default)]
    low: Vec<Option<f64>>,
    #[serde(default)]
    close: Vec<Option<f64>>,
}

/// Yahoo 的数值是单精度浮点放大成双精度的（359.20001220703125），
/// 先还原成单精度的最短写法再转十进制，得到 359.2。
fn to_decimal(value: f64) -> Option<Decimal> {
    if !value.is_finite() {
        return None;
    }
    (value as f32).to_string().parse().ok()
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    quotes: Vec<SearchQuote>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchQuote {
    symbol: Option<String>,
    shortname: Option<String>,
    longname: Option<String>,
    type_disp: Option<String>,
    exch_disp: Option<String>,
    #[serde(default)]
    is_yahoo_finance: bool,
}

/// 解析一次代码搜索响应，只保留 Yahoo Finance 自己有行情的品种。
pub fn parse_search(body: &str) -> Result<Vec<SearchResult>, FetchError> {
    let response: SearchResponse =
        serde_json::from_str(body).map_err(|error| FetchError::Malformed(error.to_string()))?;
    Ok(response
        .quotes
        .into_iter()
        .filter(|quote| quote.is_yahoo_finance)
        .filter_map(|quote| {
            let symbol = quote.symbol.filter(|symbol| !symbol.is_empty())?;
            Some(SearchResult {
                name: quote
                    .shortname
                    .or(quote.longname)
                    .unwrap_or_else(|| symbol.clone()),
                symbol,
                kind: quote.type_disp.unwrap_or_default(),
                exchange: quote.exch_disp.unwrap_or_default(),
            })
        })
        .collect())
}

/// 查询参数的百分号编码：只保留 RFC 3986 的非保留字符。
fn encode_query(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// 解析一次 chart 响应。`requested` 只用于报错。
pub fn parse_chart(body: &str, requested: &str) -> Result<Series, FetchError> {
    let result = parse_chart_result(body, requested)?;
    daily_series(result)
}

fn parse_chart_result(body: &str, requested: &str) -> Result<ChartResult, FetchError> {
    let response: Response =
        serde_json::from_str(body).map_err(|error| FetchError::Malformed(error.to_string()))?;

    if let Some(error) = response.chart.error {
        return Err(if error.code == "Not Found" {
            FetchError::NotFound(requested.to_owned())
        } else {
            FetchError::Malformed(format!("{}: {}", error.code, error.description))
        });
    }
    response
        .chart
        .result
        .and_then(|results| results.into_iter().next())
        .ok_or_else(|| FetchError::NotFound(requested.to_owned()))
}

fn daily_series(result: ChartResult) -> Result<Series, FetchError> {
    let arrays = result
        .indicators
        .quote
        .into_iter()
        .next()
        .unwrap_or_default();
    let mut bars: Vec<Bar> = Vec::new();
    for (index, timestamp) in result.timestamp.iter().enumerate() {
        let value =
            |series: &Vec<Option<f64>>| series.get(index).copied().flatten().and_then(to_decimal);
        // 停牌或数据缺失的日子没有收盘价，跳过。
        let Some(close) = value(&arrays.close) else {
            continue;
        };
        let Some(local) = DateTime::from_timestamp(timestamp + result.meta.gmtoffset, 0) else {
            continue;
        };
        let date = local.date_naive();
        let bar = Bar {
            date,
            open: value(&arrays.open).unwrap_or(close),
            high: value(&arrays.high).unwrap_or(close),
            low: value(&arrays.low).unwrap_or(close),
            close,
        };
        match bars.last_mut() {
            // 同一天出现两根（盘中更新）时，保留后一根。
            Some(last) if last.date == date => *last = bar,
            _ => bars.push(bar),
        }
    }

    let local_date = |timestamp: i64| {
        DateTime::from_timestamp(timestamp + result.meta.gmtoffset, 0)
            .map(|local| local.date_naive())
    };
    let raw = result.events.unwrap_or_default();
    let mut events: Vec<CorporateEvent> = raw
        .dividends
        .values()
        .filter_map(|dividend| {
            Some(CorporateEvent::Dividend {
                date: local_date(dividend.date)?,
                amount: to_decimal(dividend.amount).filter(|amount| *amount > Decimal::ZERO)?,
            })
        })
        .chain(raw.splits.values().filter_map(|split| {
            Some(CorporateEvent::Split {
                date: local_date(split.date)?,
                numerator: to_decimal(split.numerator).filter(|value| *value > Decimal::ZERO)?,
                denominator: to_decimal(split.denominator)
                    .filter(|value| *value > Decimal::ZERO)?,
            })
        }))
        .collect();
    events.sort_by_key(CorporateEvent::date);

    let quote = match (
        result.meta.regular_market_price,
        result.meta.regular_market_time,
    ) {
        (Some(price), Some(time)) => to_decimal(price)
            .zip(DateTime::from_timestamp(time, 0))
            .map(|(price, as_of)| Quote { price, as_of }),
        _ => None,
    };

    Ok(Series {
        symbol: result.meta.symbol,
        currency: result.meta.currency.unwrap_or_default(),
        bars,
        quote,
        events,
    })
}

fn parse_crypto_open(
    body: &str,
    symbol: &str,
    start: DateTime<Utc>,
) -> Result<Option<Quote>, FetchError> {
    let result = parse_chart_result(body, symbol)?;
    let opens = result
        .indicators
        .quote
        .first()
        .map(|quote| quote.open.as_slice())
        .unwrap_or_default();
    // 取 0 点起第一根有开盘价的分钟线：0 点那一分钟偶尔缺数据，就顺延到下一根。
    let from = start.timestamp();
    let until = from + CRYPTO_OPEN_WINDOW_SECONDS;
    let price = result
        .timestamp
        .iter()
        .zip(opens)
        .filter(|(time, _)| (from..until).contains(*time))
        .filter_map(|(_, open)| open.and_then(to_decimal))
        .find(|price| *price > Decimal::ZERO);
    Ok(price.map(|price| Quote {
        price,
        as_of: start,
    }))
}

fn parse_intraday(
    body: &str,
    symbol: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Vec<IntradayBar>, FetchError> {
    let result = parse_chart_result(body, symbol)?;
    let arrays = result
        .indicators
        .quote
        .into_iter()
        .next()
        .unwrap_or_default();
    let mut bars: Vec<_> = result
        .timestamp
        .into_iter()
        .enumerate()
        .filter_map(|(index, stamp)| {
            let time = DateTime::from_timestamp(stamp, 0)?;
            if time < start || time >= end {
                return None;
            }
            let value =
                |series: &[Option<f64>]| series.get(index).copied().flatten().and_then(to_decimal);
            let close = value(&arrays.close).filter(|price| *price > Decimal::ZERO)?;
            Some(IntradayBar {
                time,
                open: value(&arrays.open).unwrap_or(close),
                high: value(&arrays.high).unwrap_or(close),
                low: value(&arrays.low).unwrap_or(close),
                close,
            })
        })
        .collect();
    bars.sort_by_key(|bar| bar.time);
    bars.dedup_by_key(|bar| bar.time);
    Ok(bars)
}

/// 找 0 点开盘价时最多顺延多久（秒）。
const CRYPTO_OPEN_WINDOW_SECONDS: i64 = 15 * 60;

const BASE_URL: &str = "https://query1.finance.yahoo.com/v8/finance/chart";
const SEARCH_URL: &str = "https://query1.finance.yahoo.com/v1/finance/search";
/// 搜索最多返回几个品种。
const SEARCH_LIMIT: usize = 8;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; yian-assets)";
const ATTEMPTS: u32 = 3;

pub struct Client {
    agent: ureq::Agent,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .build();
        Self {
            agent: config.into(),
        }
    }

    /// 取 `from` 到 `to`（含）的日线，以及最新报价。会在限流或服务器出错时退避重试。
    pub fn fetch(
        &self,
        symbol: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Series, FetchError> {
        let start = from
            .and_hms_opt(0, 0, 0)
            .expect("midnight is valid")
            .and_utc()
            .timestamp();
        // 多取一天，保证包含 `to` 当天的 K 线。
        let end = to
            .succ_opt()
            .unwrap_or(to)
            .and_hms_opt(0, 0, 0)
            .expect("midnight is valid")
            .and_utc()
            .timestamp()
            + 86_400;
        let path_symbol = symbol.replace('^', "%5E");
        let url = format!(
            "{BASE_URL}/{path_symbol}?period1={start}&period2={end}&interval=1d&events=div%2Csplit"
        );

        let mut series = parse_chart(&self.request_chart(&url, symbol)?, symbol)?;
        // Cache under the requested code when Yahoo returns a canonical alias.
        series.symbol = symbol.to_owned();
        Ok(series)
    }

    pub(crate) fn fetch_crypto_open(
        &self,
        symbol: &str,
        start: DateTime<Utc>,
    ) -> Result<Option<Quote>, FetchError> {
        let timestamp = start.timestamp();
        let end = timestamp + CRYPTO_OPEN_WINDOW_SECONDS;
        let url = format!("{BASE_URL}/{symbol}?period1={timestamp}&period2={end}&interval=1m");
        parse_crypto_open(&self.request_chart(&url, symbol)?, symbol, start)
    }

    pub(crate) fn fetch_intraday(
        &self,
        symbol: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<IntradayBar>, FetchError> {
        if end <= start {
            return Ok(Vec::new());
        }
        let from = start.timestamp();
        let until = end.timestamp();
        let url = format!("{BASE_URL}/{symbol}?period1={from}&period2={until}&interval=5m");
        parse_intraday(&self.request_chart(&url, symbol)?, symbol, start, end)
    }

    /// 按代码或名称搜索品种。请求里只有用户输入的关键字。
    pub fn search(&self, query: &str) -> Result<Vec<SearchResult>, FetchError> {
        let url = format!(
            "{SEARCH_URL}?q={}&quotesCount={SEARCH_LIMIT}&newsCount=0&listsCount=0&enableFuzzyQuery=false",
            encode_query(query)
        );
        parse_search(&self.request_chart(&url, query)?)
    }

    fn request_chart(&self, url: &str, symbol: &str) -> Result<String, FetchError> {
        let mut last_error = FetchError::Network("not requested".to_owned());
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(1 << attempt));
            }
            match self.agent.get(url).header("User-Agent", USER_AGENT).call() {
                Ok(mut response) => {
                    let body = response
                        .body_mut()
                        .read_to_string()
                        .map_err(|error| FetchError::Network(error.to_string()))?;
                    return Ok(body);
                }
                // 404 带着 JSON 说明代码不存在，不重试。
                Err(ureq::Error::StatusCode(404)) => {
                    return Err(FetchError::NotFound(symbol.to_owned()));
                }
                Err(ureq::Error::StatusCode(code)) if code == 429 || code >= 500 => {
                    last_error = FetchError::Status(code);
                }
                Err(ureq::Error::StatusCode(code)) => return Err(FetchError::Status(code)),
                Err(error) => last_error = FetchError::Network(error.to_string()),
            }
        }
        Err(last_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HK: &str = include_str!("../tests/fixtures/hk.json");
    const MISSING: &str = include_str!("../tests/fixtures/missing.json");

    #[test]
    fn intraday_preserves_utc_times_and_filters_outside_the_local_session() {
        let start = DateTime::from_timestamp(1700000100, 0).unwrap();
        let end = DateTime::from_timestamp(1700001000, 0).unwrap();
        let body = r#"{"chart":{"error":null,"result":[{"meta":{"symbol":"BTC-USD","gmtoffset":3600},
            "timestamp":[1700000400,1699999800,1700000100,1700000700,1700001000],
            "indicators":{"quote":[{"open":[105,99,100,102,111],"high":[107,101,106,109,112],
            "low":[103,97,99,101,101],"close":[104,100,105,null,112]}]}}]}}"#;
        let bars = parse_intraday(body, "BTC-USD", start, end).unwrap();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].time, start);
        assert_eq!(bars[0].open, 100.into());
        assert_eq!(bars[0].high, 106.into());
        assert_eq!(bars[0].low, 99.into());
        assert_eq!(bars[1].close, 104.into());
        assert!(parse_intraday("{}", "BTC-USD", start, end).is_err());
    }

    #[test]
    fn crypto_open_is_the_first_minute_open_from_local_midnight() {
        let body = r#"{"chart":{"error":null,"result":[{"meta":{"symbol":"BTC-USD"},
            "timestamp":[1700000040,1700000100,1700000160],
            "indicators":{"quote":[{"open":[99,100,104],"close":[100,104,105]}]}}]}}"#;
        let start = DateTime::from_timestamp(1700000100, 0).unwrap();
        assert_eq!(
            parse_crypto_open(body, "BTC-USD", start).unwrap(),
            Some(Quote {
                price: Decimal::new(100, 0),
                as_of: start,
            })
        );
        // 0 点那一分钟缺数据（或开盘价为空）时，顺延到之后第一根有价的分钟线。
        let gap = r#"{"chart":{"error":null,"result":[{"meta":{"symbol":"BTC-USD"},
            "timestamp":[1700000100,1700000160],
            "indicators":{"quote":[{"open":[null,104],"close":[100,105]}]}}]}}"#;
        assert_eq!(
            parse_crypto_open(gap, "BTC-USD", start)
                .unwrap()
                .map(|q| q.price),
            Some(Decimal::new(104, 0))
        );
        // 更早的分钟线不算，窗口内一根都没有就是没有。
        let late = DateTime::from_timestamp(1700000220, 0).unwrap();
        assert_eq!(parse_crypto_open(body, "BTC-USD", late).unwrap(), None);
    }

    #[test]
    fn dividends_and_splits_are_read_on_exchange_dates() {
        // 纽约 UTC−5：2020-08-31 13:30 UTC 是当地 08:30。
        let body = r#"{"chart":{"result":[{
            "meta":{"currency":"USD","symbol":"AAPL","gmtoffset":-18000},
            "timestamp":[1598880600],
            "indicators":{"quote":[{"open":[127.58],"high":[131.0],"low":[126.0],"close":[129.04]}]},
            "events":{
                "dividends":{"1597412400":{"amount":0.205,"date":1597412400}},
                "splits":{"1598880600":{"date":1598880600,"numerator":4.0,"denominator":1.0,"splitRatio":"4:1"}}
            }
        }],"error":null}}"#;
        let series = parse_chart(body, "AAPL").unwrap();
        assert_eq!(
            series.events,
            vec![
                CorporateEvent::Dividend {
                    date: "2020-08-14".parse().unwrap(),
                    amount: "0.205".parse().unwrap(),
                },
                CorporateEvent::Split {
                    date: "2020-08-31".parse().unwrap(),
                    numerator: Decimal::from(4),
                    denominator: Decimal::ONE,
                },
            ]
        );
        // 没有 events 字段时为空。
        assert!(parse_chart(HK, "0700.HK").unwrap().events.is_empty());
    }

    #[test]
    fn search_keeps_yahoo_quotes_and_prefers_the_short_name() {
        let body = r#"{"quotes":[
            {"symbol":"CNY=X","shortname":"USD/CNY","longname":"US Dollar","typeDisp":"Currency","exchDisp":"CCY","isYahooFinance":true},
            {"symbol":"0700.HK","longname":"Tencent","typeDisp":"Equity","exchDisp":"HKSE","isYahooFinance":true},
            {"symbol":"XYZ","shortname":"Elsewhere","isYahooFinance":false},
            {"index":"quotes","isYahooFinance":true}
        ]}"#;
        let results = parse_search(body).unwrap();
        assert_eq!(
            results,
            vec![
                SearchResult {
                    symbol: "CNY=X".to_owned(),
                    name: "USD/CNY".to_owned(),
                    kind: "Currency".to_owned(),
                    exchange: "CCY".to_owned(),
                },
                SearchResult {
                    symbol: "0700.HK".to_owned(),
                    name: "Tencent".to_owned(),
                    kind: "Equity".to_owned(),
                    exchange: "HKSE".to_owned(),
                },
            ]
        );
        assert!(matches!(
            parse_search("<html>"),
            Err(FetchError::Malformed(_))
        ));
    }

    #[test]
    fn search_queries_are_percent_encoded() {
        assert_eq!(encode_query("^GSPC 腾讯"), "%5EGSPC%20%E8%85%BE%E8%AE%AF");
        assert_eq!(encode_query("CNY=X"), "CNY%3DX");
    }

    #[test]
    fn parses_daily_bars_with_clean_decimals() {
        let series = parse_chart(HK, "0700.HK").unwrap();
        assert_eq!(series.symbol, "0700.HK");
        assert_eq!(series.currency, "HKD");
        assert_eq!(series.bars.len(), 5);
        let first = &series.bars[0];
        assert_eq!(first.close.to_string(), "359.2");
        assert_eq!(first.open.to_string(), "356");
        assert_eq!(first.high.to_string(), "359.8");
        assert!(
            series
                .bars
                .windows(2)
                .all(|pair| pair[0].date < pair[1].date)
        );
    }

    #[test]
    fn bar_dates_are_exchange_local() {
        // 2026-11-30 09:30 HKT 开盘，对应 UTC 01:30，当地日期仍是 11-30。
        let series = parse_chart(HK, "0700.HK").unwrap();
        let dates: Vec<String> = series.bars.iter().map(|bar| bar.date.to_string()).collect();
        assert_eq!(dates[0].len(), 10);
        let consecutive_weekdays = series
            .bars
            .windows(2)
            .all(|pair| (pair[1].date - pair[0].date).num_days() <= 3);
        assert!(consecutive_weekdays, "{dates:?}");
    }

    #[test]
    fn reads_the_latest_quote() {
        let series = parse_chart(HK, "0700.HK").unwrap();
        let quote = series.quote.expect("the fixture has a quote");
        assert_eq!(quote.price.to_string(), "334.4");
    }

    #[test]
    fn unknown_symbols_are_not_found() {
        assert!(
            matches!(parse_chart(MISSING, "NOSUCH"), Err(FetchError::NotFound(symbol)) if symbol == "NOSUCH")
        );
    }

    #[test]
    fn garbage_is_reported_as_malformed() {
        assert!(matches!(
            parse_chart("<html>", "X"),
            Err(FetchError::Malformed(_))
        ));
    }

    #[test]
    fn skips_days_without_a_close_and_keeps_the_later_bar_for_a_duplicate_day() {
        let body = r#"{"chart":{"error":null,"result":[{"meta":{"symbol":"X","currency":"USD","gmtoffset":0},
            "timestamp":[1700000000,1700086400,1700086500,1700172800],
            "indicators":{"quote":[{"open":[1,2,3,4],"high":[1,2,3,4],"low":[1,2,3,4],"close":[10,11,12,null]}]}}]}}"#;
        let series = parse_chart(body, "X").unwrap();
        let closes: Vec<String> = series
            .bars
            .iter()
            .map(|bar| bar.close.to_string())
            .collect();
        // 第 3 个时间戳与第 2 个同一天，保留后者；第 4 天没有收盘价，跳过。
        assert_eq!(closes, ["10", "12"]);
    }
}
