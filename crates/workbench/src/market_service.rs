use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Local, Utc};
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task};
use ledger::{Fiat, Ledger};
use market::{Fetcher, PriceBook};

use crate::storage::Storage;

/// 进行中的一批取价。丢掉它（被新的一批替换或清空）时，后台线程不再发新请求。
struct Fetching {
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Fetching {
    fn new(stop: Arc<AtomicBool>, task: Task<()>) -> Self {
        Self { stop, _task: task }
    }
}

impl Drop for Fetching {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarketStatus {
    /// 还没有请求过。
    Idle,
    Refreshing,
    /// 缓存已经满足需要，没有发请求。
    UpToDate,
    /// 请求完成。`failed` 是没取到的代码，这些品种用缓存或标为缺失。
    Updated {
        at: DateTime<Utc>,
        failed: Vec<String>,
        /// 所有请求都因为网络不可用或超时而失败。
        offline: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketEvent {
    PricesChanged,
}

/// 代码搜索的状态。
pub(crate) enum SymbolSearch {
    Loading,
    Ready(Vec<market::SearchResult>),
    Failed,
}

/// 停止输入多久之后才发搜索请求。
pub(crate) const SEARCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);

pub(crate) enum IntradayStatus {
    Loading,
    Ready(Vec<market::IntradayBar>),
    Unavailable,
}

/// 行情的唯一数据源：内存行情簿，加上后台取价和本机缓存。
pub struct MarketService {
    storage: Storage,
    fetcher: Arc<dyn Fetcher>,
    book: PriceBook,
    status: MarketStatus,
    /// 进行中的取价。换成新的会取消旧的。
    task: Option<Fetching>,
    /// 为行情页取更长历史的任务，和估值取价互不影响。
    history_task: Option<Fetching>,
    history_failed: Vec<String>,
    crypto_day: Option<DateTime<Utc>>,
    intraday_day: Option<DateTime<Utc>>,
    intraday: BTreeMap<String, IntradayStatus>,
    intraday_tasks: BTreeMap<String, Task<()>>,
    /// 最近一次搜索的关键字和结果。换关键字会丢掉进行中的搜索。
    search_query: String,
    search: Option<SymbolSearch>,
    search_task: Option<Task<()>>,
    price_generation: usize,
    last_price_change: Option<std::time::Instant>,
    /// 最近一次取价里最新价变了的品种：涨为 true。供价格闪一下涨跌色。
    moves: BTreeMap<String, bool>,
    /// 行情簿每变一次加一，供估值缓存判断是否过期。
    book_revision: u64,
}

impl EventEmitter<MarketEvent> for MarketService {}

impl MarketService {
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        let revision = self.book_revision.wrapping_add(1);
        *self = Self::new(self.storage.clone(), self.fetcher.clone());
        self.book_revision = revision;
        cx.emit(MarketEvent::PricesChanged);
        cx.notify();
    }
    pub fn new(storage: Storage, fetcher: Arc<dyn Fetcher>) -> Self {
        // 先读缓存，没有网络也能估值。
        let book = storage
            .with(|store| store.load_price_book())
            .and_then(Result::ok)
            .unwrap_or_default();
        Self {
            storage,
            fetcher,
            book,
            status: MarketStatus::Idle,
            task: None,
            history_task: None,
            history_failed: Vec::new(),
            crypto_day: None,
            intraday_day: None,
            intraday: BTreeMap::new(),
            intraday_tasks: BTreeMap::new(),
            search_query: String::new(),
            search: None,
            search_task: None,
            price_generation: 0,
            last_price_change: None,
            moves: BTreeMap::new(),
            book_revision: 0,
        }
    }

    pub fn global(cx: &App) -> Entity<MarketService> {
        cx.global::<GlobalMarket>().0.clone()
    }

    pub fn book(&self) -> &PriceBook {
        &self.book
    }

    pub fn book_revision(&self) -> u64 {
        self.book_revision
    }

    pub(crate) fn price_fade(&self) -> Option<usize> {
        self.last_price_change
            .filter(|instant| instant.elapsed() < crate::ui::PRICE_FADE_DURATION)
            .map(|_| self.price_generation)
    }

    /// 这个品种的价格刚刚变过：返回（本次取价的序号，是否上涨），闪烁结束后返回 `None`。
    pub(crate) fn price_flash(&self, symbol: &str) -> Option<(usize, bool)> {
        let rising = *self.moves.get(symbol)?;
        self.last_price_change
            .filter(|instant| instant.elapsed() < crate::ui::PRICE_FLASH_DURATION)
            .map(|_| (self.price_generation, rising))
    }

    fn mark_price_change(&mut self) {
        self.price_generation = self.price_generation.wrapping_add(1);
        self.last_price_change = Some(std::time::Instant::now());
    }

    pub fn status(&self) -> &MarketStatus {
        &self.status
    }

    /// 清掉本机的行情缓存，不影响账本。下次估值时重新取价。
    pub fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if let Some(Err(error)) = self.storage.with(|store| store.clear_prices()) {
            eprintln!("cannot clear the quote cache: {error}");
        }
        self.book = PriceBook::new();
        self.book_revision += 1;
        self.task = None;
        // 进行中的历史行情任务也要丢掉，否则完成后又会把数据写回刚清空的缓存。
        self.history_task = None;
        self.history_failed.clear();
        self.status = MarketStatus::Idle;
        self.intraday.clear();
        self.intraday_tasks.clear();
        cx.emit(MarketEvent::PricesChanged);
        cx.notify();
    }

    pub(crate) fn intraday(&self, symbol: &str) -> Option<&IntradayStatus> {
        if self.intraday_day != market::day_start(Local::now()) {
            return None;
        }
        self.intraday.get(symbol)
    }

    pub(crate) fn load_intraday(&mut self, symbol: String, force: bool, cx: &mut Context<Self>) {
        let now = Local::now();
        let Some(start) = market::day_start(now) else {
            return;
        };
        if self.intraday_day != Some(start) {
            self.intraday_day = Some(start);
            self.intraday.clear();
            self.intraday_tasks.clear();
        }
        if self.intraday_tasks.contains_key(&symbol)
            || (!force && self.intraday.contains_key(&symbol))
        {
            return;
        }
        self.intraday
            .insert(symbol.clone(), IntradayStatus::Loading);
        cx.notify();
        let fetcher = self.fetcher.clone();
        let requested = symbol.clone();
        let completion = symbol.clone();
        let end = now.to_utc();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { fetcher.fetch_intraday(&requested, start, end) })
                .await;
            this.update(cx, |this, cx| {
                this.intraday_tasks.remove(&completion);
                let status = match result {
                    Ok(bars) if !bars.is_empty() => {
                        this.mark_price_change();
                        IntradayStatus::Ready(bars)
                    }
                    _ => IntradayStatus::Unavailable,
                };
                this.intraday.insert(completion, status);
                cx.notify();
            })
            .ok();
        });
        self.intraday_tasks.insert(symbol, task);
    }

    /// `query` 的搜索结果。关键字和最近一次搜索不同时返回 `None`。
    pub(crate) fn symbol_search(&self, query: &str) -> Option<&SymbolSearch> {
        (self.search_query == query.trim())
            .then_some(self.search.as_ref())
            .flatten()
    }

    /// 按代码或名称搜索行情，停止输入一会儿后才发请求。
    pub(crate) fn search_symbols(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = query.trim();
        if query == self.search_query {
            return;
        }
        self.search_query = query.to_owned();
        self.search_task = None;
        if query.is_empty() {
            self.search = None;
            cx.notify();
            return;
        }
        self.search = Some(SymbolSearch::Loading);
        cx.notify();
        let fetcher = self.fetcher.clone();
        let requested = query.to_owned();
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let query = requested.clone();
            let result = cx
                .background_spawn(async move { fetcher.search(&query) })
                .await;
            this.update(cx, |this, cx| {
                if this.search_query != requested {
                    return;
                }
                this.search_task = None;
                this.search = Some(match result {
                    Ok(results) => SymbolSearch::Ready(results),
                    Err(_) => SymbolSearch::Failed,
                });
                cx.notify();
            })
            .ok();
        }));
    }

    /// 行情页正在取更长的历史。
    pub fn is_loading_history(&self) -> bool {
        self.history_task.is_some()
    }

    /// 取历史失败的代码。
    pub fn history_failed(&self) -> &[String] {
        &self.history_failed
    }

    /// 为行情页取这些品种近五年的日线。缓存已经覆盖就什么也不做。
    pub fn load_history(&mut self, symbols: &[String], cx: &mut Context<Self>) {
        if self.history_task.is_some() {
            return;
        }
        let now = Utc::now();
        let today = Local::now().date_naive();
        let needed: Vec<market::Need> = symbols
            .iter()
            .map(|symbol| market::Need {
                symbol: symbol.clone(),
                from: today - chrono::Duration::days(1830),
                to: today,
            })
            .collect();
        let coverage = self
            .storage
            .with(|store| store.price_coverage())
            .and_then(Result::ok)
            .unwrap_or_default();
        let jobs = market::plan(needed, &coverage, now, today, false);
        if jobs.is_empty() {
            return;
        }
        self.history_failed
            .retain(|failed| !symbols.contains(failed));
        let fetcher = self.fetcher.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        self.history_task = Some(Fetching::new(
            stop,
            cx.spawn(async move |this, cx| {
                let requested = jobs.clone();
                let results = cx
                    .background_spawn(async move {
                        market::fetch_all(fetcher.as_ref(), &requested, &flag)
                    })
                    .await;
                this.update(cx, |this, cx| {
                    let failed =
                        this.absorb(jobs.into_iter().zip(results).collect(), now, "history");
                    this.history_failed.extend(failed);
                    this.history_task = None;
                    cx.emit(MarketEvent::PricesChanged);
                    cx.notify();
                })
                .ok();
            }),
        ));
        cx.notify();
    }

    pub fn is_refreshing(&self) -> bool {
        self.status == MarketStatus::Refreshing
    }

    pub(crate) fn crypto_day_changed(&self, now: DateTime<Local>) -> bool {
        self.crypto_day.is_some_and(|previous| {
            market::day_start(now).is_some_and(|day| {
                previous != day && now.to_utc() - day >= chrono::Duration::minutes(1)
            })
        })
    }

    /// 取这本账本估值需要、而缓存里没有（或太旧）的行情。`force` 表示用户主动刷新，
    /// 含今天的范围不管缓存新旧都重取。
    pub fn refresh(&mut self, ledger: &Ledger, display: Fiat, force: bool, cx: &mut Context<Self>) {
        self.refresh_with(ledger, display, &[], force, cx);
    }

    /// 同 [`Self::refresh`]，另外取 `extra` 里的行情（手动关注、对比基准）。
    pub(crate) fn refresh_with(
        &mut self,
        ledger: &Ledger,
        display: Fiat,
        extra: &[market::Need],
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if ledger.snapshots().is_empty() && extra.is_empty() {
            self.task = None;
            self.status = MarketStatus::Idle;
            self.crypto_day = None;
            cx.notify();
            return;
        }
        let local_now = Local::now();
        let now = local_now.to_utc();
        let today = local_now.date_naive();
        let mut needed = market::needs(ledger, display, today);
        for extra in extra {
            if let Some(need) = needed.iter_mut().find(|need| need.symbol == extra.symbol) {
                need.from = need.from.min(extra.from);
                need.to = need.to.max(extra.to);
            } else {
                needed.push(extra.clone());
            }
        }
        let start = market::day_start(local_now);
        let crypto_symbols = ledger
            .latest()
            .into_iter()
            .flat_map(|snapshot| snapshot.positions())
            .filter_map(|position| match position.holding() {
                ledger::Holding::Crypto(coin) => {
                    market::Instrument::CryptoInUsd(coin.asset()).yahoo_symbol()
                }
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        if crypto_symbols.is_empty() {
            self.crypto_day = None;
        } else if let Some(start) = start {
            // 午夜后的首根分钟线尚未完成时保留重试机会。
            if now - start >= chrono::Duration::minutes(1) {
                self.crypto_day = Some(start);
            } else if self.crypto_day.is_none() {
                self.crypto_day = market::day_start(local_now - chrono::Duration::minutes(1));
            }
        }
        let opens: Vec<_> = crypto_symbols
            .into_iter()
            .filter(|symbol| {
                start.is_some_and(|start| self.book.crypto_open(symbol, start).is_none())
            })
            .collect();
        let coverage = self
            .storage
            .with(|store| store.price_coverage())
            .and_then(Result::ok)
            .unwrap_or_default();
        let jobs = market::plan(needed, &coverage, now, today, force);

        if jobs.is_empty() && opens.is_empty() {
            self.task = None;
            self.status = MarketStatus::UpToDate;
            cx.notify();
            return;
        }

        self.status = MarketStatus::Refreshing;
        cx.notify();

        let fetcher = self.fetcher.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        self.task = Some(Fetching::new(
            stop,
            cx.spawn(async move |this, cx| {
                let (results, references) = cx
                    .background_spawn(async move {
                        let results = market::fetch_all(fetcher.as_ref(), &jobs, &flag);
                        let references = start.map_or_else(Vec::new, |start| {
                            let prices =
                                market::fetch_crypto_opens(fetcher.as_ref(), &opens, start, &flag);
                            opens.into_iter().zip(prices).collect()
                        });
                        let results = jobs.into_iter().zip(results).collect::<Vec<_>>();
                        (results, references)
                    })
                    .await;
                this.update(cx, |this, cx| {
                    for (symbol, reference) in references {
                        match reference {
                            Ok(Some(open)) => {
                                this.book.insert_crypto_open(symbol, open);
                                this.book_revision += 1;
                            }
                            Ok(None) => {}
                            Err(error) => eprintln!(
                                "cannot read the local opening price of {symbol}: {error}"
                            ),
                        }
                    }
                    this.finish(results, now, cx);
                })
                .ok();
            }),
        ));
    }

    /// 取到的行情在一个事务里写进缓存，再放进行情簿。返回没取到的代码。
    fn absorb(
        &mut self,
        results: Vec<(market::Need, Result<market::Series, market::FetchError>)>,
        now: DateTime<Utc>,
        what: &str,
    ) -> Vec<String> {
        let mut fetched = Vec::new();
        let mut failed = Vec::new();
        for (need, result) in results {
            match result {
                Ok(series) => fetched.push((need, series)),
                Err(error) => {
                    eprintln!("cannot fetch {what} for {}: {error}", need.symbol);
                    failed.push(need.symbol);
                }
            }
        }
        let batch: Vec<_> = fetched
            .iter()
            .map(|(need, series)| (series, need.from, need.to))
            .collect();
        if let Some(Err(error)) = self.storage.with(|store| store.put_many(&batch, now)) {
            eprintln!("cannot cache quotes: {error}");
        }
        self.moves.clear();
        for (_, series) in fetched {
            let symbol = series.symbol.clone();
            let before = self.book.latest(&symbol).map(|price| price.value);
            self.book.insert(series);
            self.book_revision += 1;
            let after = self.book.latest(&symbol).map(|price| price.value);
            if let (Some(before), Some(after)) = (before, after)
                && before != after
            {
                self.moves.insert(symbol, after > before);
            }
        }
        failed
    }

    fn finish(
        &mut self,
        results: Vec<(market::Need, Result<market::Series, market::FetchError>)>,
        now: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) {
        let only_references = results.is_empty();
        let offline = !results.is_empty()
            && results
                .iter()
                .all(|(_, result)| matches!(result, Err(market::FetchError::Network(_))));
        let failed = self.absorb(results, now, "quotes");
        self.task = None;
        self.status = if only_references {
            MarketStatus::UpToDate
        } else {
            MarketStatus::Updated {
                at: now,
                failed,
                offline,
            }
        };
        if !only_references && !offline {
            self.mark_price_change();
        }
        cx.emit(MarketEvent::PricesChanged);
        cx.notify();
    }
}

struct GlobalMarket(Entity<MarketService>);

impl Global for GlobalMarket {}

pub(crate) fn install(cx: &mut App, storage: Storage, fetcher: Arc<dyn Fetcher>) {
    let service = cx.new(|_| MarketService::new(storage, fetcher));
    cx.set_global(GlobalMarket(service));
}
