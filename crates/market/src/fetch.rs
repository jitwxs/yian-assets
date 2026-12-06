use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use chrono::{DateTime, Utc};

use crate::{Client, FetchError, IntradayBar, Need, Quote, SearchResult, Series};

/// 取一段行情。换成假的实现就能在没有网络的环境里测试。
pub trait Fetcher: Send + Sync {
    fn fetch(&self, need: &Need) -> Result<Series, FetchError>;

    fn fetch_crypto_open(
        &self,
        _symbol: &str,
        _start: DateTime<Utc>,
    ) -> Result<Option<Quote>, FetchError> {
        Ok(None)
    }
    fn fetch_intraday(
        &self,
        _symbol: &str,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> Result<Vec<IntradayBar>, FetchError> {
        Ok(Vec::new())
    }
    /// 按代码或名称搜索品种。
    fn search(&self, _query: &str) -> Result<Vec<SearchResult>, FetchError> {
        Ok(Vec::new())
    }
}

impl Fetcher for Client {
    fn fetch(&self, need: &Need) -> Result<Series, FetchError> {
        Client::fetch(self, &need.symbol, need.from, need.to)
    }

    fn fetch_crypto_open(
        &self,
        symbol: &str,
        start: DateTime<Utc>,
    ) -> Result<Option<Quote>, FetchError> {
        Client::fetch_crypto_open(self, symbol, start)
    }
    fn fetch_intraday(
        &self,
        symbol: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<IntradayBar>, FetchError> {
        Client::fetch_intraday(self, symbol, start, end)
    }
    fn search(&self, query: &str) -> Result<Vec<SearchResult>, FetchError> {
        Client::search(self, query)
    }
}

/// 同时最多几个请求。Yahoo 会限流，不要太多。
pub const CONCURRENCY: usize = 4;

/// 并发取一批行情，结果顺序与 `needs` 一致。`stop` 置位后不再发新请求，
/// 没发出的项得到 [`FetchError::Cancelled`]；已经发出的请求会等它回来。
pub fn fetch_all(
    fetcher: &dyn Fetcher,
    needs: &[Need],
    stop: &AtomicBool,
) -> Vec<Result<Series, FetchError>> {
    parallel_fetch(needs, stop, |need| fetcher.fetch(need))
}

pub fn fetch_crypto_opens(
    fetcher: &dyn Fetcher,
    symbols: &[String],
    start: DateTime<Utc>,
    stop: &AtomicBool,
) -> Vec<Result<Option<Quote>, FetchError>> {
    parallel_fetch(symbols, stop, |symbol| {
        fetcher.fetch_crypto_open(symbol, start)
    })
}

fn parallel_fetch<T: Sync, R: Send>(
    needs: &[T],
    stop: &AtomicBool,
    fetch: impl Fn(&T) -> Result<R, FetchError> + Sync,
) -> Vec<Result<R, FetchError>> {
    let results = Mutex::new((0..needs.len()).map(|_| None).collect::<Vec<_>>());
    let next = AtomicUsize::new(0);

    std::thread::scope(|scope| {
        for _ in 0..CONCURRENCY.min(needs.len()) {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    let Some(need) = needs.get(index) else { break };
                    let result = fetch(need);
                    results
                        .lock()
                        .expect("no worker panics while holding the lock")[index] = Some(result);
                }
            });
        }
    });

    results
        .into_inner()
        .expect("all workers have finished")
        .into_iter()
        .map(|result| result.unwrap_or(Err(FetchError::Cancelled)))
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    struct Echo;

    impl Fetcher for Echo {
        fn fetch(&self, need: &Need) -> Result<Series, FetchError> {
            if need.symbol == "BAD" {
                return Err(FetchError::NotFound("BAD".to_owned()));
            }
            Ok(Series {
                symbol: need.symbol.clone(),
                currency: "USD".to_owned(),
                bars: Vec::new(),
                events: Vec::new(),
                quote: None,
            })
        }
    }

    #[test]
    fn results_keep_the_order_of_the_requests_and_errors_stay_in_place() {
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let needs: Vec<Need> = ["A", "B", "BAD", "D", "E", "F", "G"]
            .into_iter()
            .map(|symbol| Need {
                symbol: symbol.to_owned(),
                from: day,
                to: day,
            })
            .collect();
        let results = fetch_all(&Echo, &needs, &AtomicBool::new(false));
        assert_eq!(results.len(), 7);
        for (need, result) in needs.iter().zip(&results) {
            match result {
                Ok(series) => assert_eq!(series.symbol, need.symbol),
                Err(_) => assert_eq!(need.symbol, "BAD"),
            }
        }
    }

    #[test]
    fn a_stopped_batch_sends_no_more_requests() {
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let needs: Vec<Need> = (0..20)
            .map(|index| Need {
                symbol: format!("S{index}"),
                from: day,
                to: day,
            })
            .collect();
        let results = fetch_all(&Echo, &needs, &AtomicBool::new(true));
        assert_eq!(results.len(), 20);
        assert!(
            results
                .iter()
                .all(|result| matches!(result, Err(FetchError::Cancelled)))
        );
    }

    #[test]
    fn nothing_to_fetch_is_fine() {
        assert!(fetch_all(&Echo, &[], &AtomicBool::new(false)).is_empty());
    }
}
