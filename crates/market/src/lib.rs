//! 行情：Yahoo Finance 日线、内存行情簿，以及估值需要哪些价格。
//!
//! 请求里只有代码、日期和用户输入的搜索关键字，没有任何金额或数量。

mod book;
mod fetch;
mod instrument;
mod needs;
mod plan;
mod stats;
mod types;
mod yahoo;

pub use book::{MAX_FALLBACK_DAYS, Price, PriceBook, day_start};
pub use fetch::{CONCURRENCY, Fetcher, fetch_all, fetch_crypto_opens};
pub use instrument::{Instrument, instruments_for};
pub use needs::{Need, needs};
pub use plan::{Cached, QUOTE_MAX_AGE, plan};
pub use stats::{DividendSummary, Span, Stats, bars_in, dividend_summary, splits_after, stats};
pub use types::{Bar, CorporateEvent, IntradayBar, Quote, SearchResult, Series};
pub use yahoo::{Client, FetchError, parse_chart, parse_search};
