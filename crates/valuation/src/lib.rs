//! 估值：把快照里的持仓按行情折算成计价货币。
//!
//! 纯计算，不联网、不读文件。取不到的价格不会被猜出来：
//! 能退回成本的退回成本并标注，其余标为「缺失」，不计入合计。

use chrono::NaiveDate;
use rust_i18n::t;

rust_i18n::i18n!("locales", fallback = "en");

mod allocation;
mod analysis;
mod calendar;
mod dividends;
mod holdings;
mod map;
mod portfolio;
mod risk;
mod trends;

use ledger::{Fiat, Holding, Snapshot};
use market::{Instrument, Price, PriceBook};
use rust_decimal::Decimal;

/// 一金衡盎司的克数：31.1034768。
pub(crate) const GRAMS_PER_TROY_OUNCE: Decimal = Decimal::from_parts(311_034_768, 0, 0, false, 7);

/// 用哪一天的价格。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// 快照当天的收盘价。非交易日取之前最近一个交易日。
    SnapshotDate,
    /// 最新价，用于「按现价估算最新一期持仓」的实时市值。
    Latest,
}

/// 价格比参考日早超过这么多天才提示「偏旧」：周末加一天假期不算。
pub const STALE_PRICE_DAYS: i64 = 4;

/// 一项持仓的价值是怎么得到的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// 行情价。`as_of` 是实际取价的日期，可能早于快照日。
    Market { as_of: NaiveDate },
    /// 固定的换算：人民币本身，或固定按 1 美元计的稳定币。
    Fixed,
    /// 行情缺失，退回按成本估值。
    Cost,
    /// 无法估值，不计入合计。
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValuedPosition {
    account: String,
    label: String,
    value: Option<Decimal>,
    source: Source,
}

impl ValuedPosition {
    pub fn account(&self) -> &str {
        &self.account
    }

    /// 持仓的简短名称，例如「AAPL」「CNY」「金条」。
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 折合计价货币的价值。缺失时为 `None`。
    pub fn value(&self) -> Option<Decimal> {
        self.value
    }

    pub fn source(&self) -> Source {
        self.source
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Valuation {
    date: NaiveDate,
    currency: Fiat,
    basis: Basis,
    positions: Vec<ValuedPosition>,
}

impl Valuation {
    pub fn date(&self) -> NaiveDate {
        self.date
    }

    pub fn currency(&self) -> Fiat {
        self.currency
    }

    pub fn basis(&self) -> Basis {
        self.basis
    }

    pub fn positions(&self) -> &[ValuedPosition] {
        &self.positions
    }

    /// 净资产：已估值持仓之和，负债已扣除。
    pub fn net_worth(&self) -> Decimal {
        self.positions
            .iter()
            .filter_map(ValuedPosition::value)
            .sum()
    }

    /// 总资产：价值为正的持仓之和。
    pub fn assets(&self) -> Decimal {
        self.positions
            .iter()
            .filter_map(ValuedPosition::value)
            .filter(|value| value.is_sign_positive())
            .sum()
    }

    /// 总负债：价值为负的持仓之和，取正数。
    pub fn liabilities(&self) -> Decimal {
        -self
            .positions
            .iter()
            .filter_map(ValuedPosition::value)
            .filter(|value| value.is_sign_negative())
            .sum::<Decimal>()
    }

    /// 没能估值、被排除在合计之外的持仓数。
    pub fn missing(&self) -> usize {
        self.count(|source| source == Source::Missing)
    }

    /// 退回按成本估值的持仓数。
    pub fn cost_based(&self) -> usize {
        self.count(|source| source == Source::Cost)
    }

    /// 用到的行情价（含换算汇率、基金净值）里最早的取价日期。没有行情价时为 `None`。
    pub fn oldest_price(&self) -> Option<NaiveDate> {
        self.positions
            .iter()
            .filter_map(|position| match position.source {
                Source::Market { as_of } => Some(as_of),
                _ => None,
            })
            .min()
    }

    /// 最早的取价日期比 `reference` 早多少天。按记录日估值时 `reference` 是快照日，
    /// 按现价估值时是今天。
    pub fn price_lag_days(&self, reference: NaiveDate) -> Option<i64> {
        self.oldest_price()
            .map(|as_of| (reference - as_of).num_days().max(0))
    }

    /// 相对快照日的 [`Self::price_lag_days`]。
    pub fn max_price_lag_days(&self) -> Option<i64> {
        self.price_lag_days(self.date)
    }

    /// 价格比 `reference` 早超过 [`STALE_PRICE_DAYS`] 天时返回天数，用来提示「价格偏旧」。
    pub fn stale_price_days(&self, reference: NaiveDate) -> Option<i64> {
        self.price_lag_days(reference)
            .filter(|days| *days > STALE_PRICE_DAYS)
    }

    fn count(&self, matches: impl Fn(Source) -> bool) -> usize {
        self.positions
            .iter()
            .filter(|position| matches(position.source))
            .count()
    }
}

/// 给一期快照估值。
pub fn value_snapshot(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    basis: Basis,
) -> Valuation {
    let pricer = Pricer {
        book,
        date: snapshot.date(),
        basis,
    };
    let base = pricer.cny_per(display);

    let positions = snapshot
        .positions()
        .iter()
        .map(|position| {
            let (label, converted) = pricer.value_in_cny(position.holding());
            // 计价货币的汇率缺失时，所有金额都没法折算。
            let (value, source) = match (converted, base) {
                (Some((cny, source)), Some((base, base_source))) => match cny.checked_div(base) {
                    Some(value) => (Some(value), via_display_rate(source, base_source)),
                    None => (None, Source::Missing),
                },
                _ => (None, Source::Missing),
            };
            ValuedPosition {
                account: position.account().to_owned(),
                label,
                value,
                source,
            }
        })
        .collect();

    Valuation {
        date: snapshot.date(),
        currency: display,
        basis,
        positions,
    }
}

struct Pricer<'a> {
    book: &'a PriceBook,
    date: NaiveDate,
    basis: Basis,
}

type Priced = (Decimal, Source);

impl Pricer<'_> {
    fn price(&self, instrument: &Instrument) -> Option<Price> {
        let symbol = instrument.yahoo_symbol()?;
        match self.basis {
            Basis::SnapshotDate => self.book.close_on(&symbol, self.date),
            // 最新价没有时，退回快照日的收盘价，总比没有强，来源日期会如实标出。
            Basis::Latest => self
                .book
                .latest(&symbol)
                .or_else(|| self.book.close_on(&symbol, self.date)),
        }
    }

    /// 一单位该法币值多少人民币。
    fn cny_per(&self, fiat: Fiat) -> Option<Priced> {
        if fiat == Fiat::Cny {
            return Some((Decimal::ONE, Source::Fixed));
        }
        let price = self.price(&Instrument::FiatInCny(fiat))?;
        Some((price.value, Source::Market { as_of: price.date }))
    }

    fn usd_per_crypto(&self, asset: ledger::Crypto) -> Option<Priced> {
        match self.price(&Instrument::CryptoInUsd(asset)) {
            Some(price) => Some((price.value, Source::Market { as_of: price.date })),
            // USDG 固定按 1 美元计，Yahoo 上同名代码是另一个币。
            None if asset == ledger::Crypto::Usdg => Some((Decimal::ONE, Source::Fixed)),
            None => None,
        }
    }

    /// 一克黄金值多少人民币：COMEX 金价（美元每盎司）× 美元汇率 ÷ 每盎司克数。
    fn cny_per_gram_of_gold(&self) -> Option<Priced> {
        let gold = self.price(&Instrument::GoldInUsd)?;
        let (usd, usd_source) = self.cny_per(Fiat::Usd)?;
        Some((
            gold.value.checked_mul(usd)? / GRAMS_PER_TROY_OUNCE,
            older(Source::Market { as_of: gold.date }, usd_source),
        ))
    }

    /// 持仓折合人民币的价值。
    fn value_in_cny(&self, holding: &Holding) -> (String, Option<Priced>) {
        match holding {
            Holding::Fiat(balance) => (
                balance.currency().code().to_owned(),
                self.cny_per(balance.currency())
                    .and_then(|(rate, source)| Some((balance.amount().checked_mul(rate)?, source))),
            ),
            Holding::TermDeposit(deposit) => (
                deposit.name().to_owned(),
                self.cny_per(deposit.currency())
                    .and_then(|(rate, source)| Some((deposit.amount().checked_mul(rate)?, source))),
            ),
            Holding::Crypto(balance) => {
                let value = self
                    .usd_per_crypto(balance.asset())
                    .zip(self.cny_per(Fiat::Usd))
                    .and_then(|((price, price_source), (usd, usd_source))| {
                        Some((
                            balance.amount().checked_mul(price)?.checked_mul(usd)?,
                            older(price_source, usd_source),
                        ))
                    });
                (balance.asset().code().to_owned(), value)
            }
            Holding::Gold(balance) => (
                t!("gold").to_string(),
                self.cny_per_gram_of_gold().and_then(|(per_gram, source)| {
                    Some((balance.grams().checked_mul(per_gram)?, source))
                }),
            ),
            Holding::GoldBar(bar) => (
                bar.name().to_owned(),
                self.cny_per_gram_of_gold().and_then(|(per_gram, source)| {
                    Some((bar.grams().checked_mul(per_gram)?, source))
                }),
            ),
            Holding::Fund(fund) => (
                fund.name().to_owned(),
                fund.units().checked_mul(fund.nav()).map(|value| {
                    (
                        value,
                        fund.nav_date()
                            .map_or(Source::Fixed, |as_of| Source::Market { as_of }),
                    )
                }),
            ),
            Holding::Stock(stock) => {
                let label = stock.symbol().code().to_owned();
                let quoted = self
                    .price(&Instrument::Stock(stock.symbol().clone()))
                    .zip(self.cny_per(stock.symbol().trading_currency()))
                    .and_then(|(price, (rate, rate_source))| {
                        Some((
                            stock
                                .quantity()
                                .checked_mul(price.value)?
                                .checked_mul(rate)?,
                            older(Source::Market { as_of: price.date }, rate_source),
                        ))
                    });
                // 没有行情就按总成本估值，并标明。
                let value = quoted.or_else(|| {
                    self.cny_per(stock.cost_currency()).and_then(|(rate, _)| {
                        Some((stock.total_cost().checked_mul(rate)?, Source::Cost))
                    })
                });
                (label, value)
            }
        }
    }
}

/// 两个来源合并时，保留更差的那个：取价日期更早的，或者是固定值之外的。
fn older(left: Source, right: Source) -> Source {
    match (left, right) {
        (Source::Market { as_of: a }, Source::Market { as_of: b }) => {
            Source::Market { as_of: a.min(b) }
        }
        (market @ Source::Market { .. }, _) | (_, market @ Source::Market { .. }) => market,
        (other, _) => other,
    }
}

/// 折成计价货币后的来源。计价货币不是人民币时，还要经过一次汇率换算：
/// 固定值因此变成行情价，行情价取两者中更早的日期。按成本估的仍标为按成本。
fn via_display_rate(source: Source, display_rate: Source) -> Source {
    match (source, display_rate) {
        (Source::Fixed | Source::Market { .. }, Source::Market { .. }) => {
            older(source, display_rate)
        }
        _ => source,
    }
}

/// 历史上一期的汇总。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub date: NaiveDate,
    pub net_worth: Decimal,
    pub assets: Decimal,
    pub liabilities: Decimal,
    /// 这一期没能估值的持仓数。
    pub missing: usize,
}

impl Point {
    /// 一期估值的汇总。
    pub fn of(valuation: &Valuation) -> Self {
        Self {
            date: valuation.date(),
            net_worth: valuation.net_worth(),
            assets: valuation.assets(),
            liabilities: valuation.liabilities(),
            missing: valuation.missing(),
        }
    }
}

/// 每一期快照按当日价格估值的结果，按日期升序。
pub fn history(ledger: &ledger::Ledger, book: &PriceBook, display: Fiat) -> Vec<Point> {
    ledger
        .snapshots()
        .iter()
        .map(|snapshot| {
            Point::of(&value_snapshot(
                snapshot,
                book,
                display,
                Basis::SnapshotDate,
            ))
        })
        .collect()
}

/// 较上期的变化：金额，以及相对上期的百分比（上期为 0 或负时没有百分比）。
pub fn change(previous: Decimal, current: Decimal) -> (Decimal, Option<Decimal>) {
    let delta = current - previous;
    let percent = (previous > Decimal::ZERO).then(|| delta / previous * Decimal::ONE_HUNDRED);
    (delta, percent)
}

impl Valuation {
    /// 某个账户在这一期的折合价值。账户没有任何持仓时为 0；
    /// 有持仓缺行情时，只加总能估值的部分。
    pub fn account_value(&self, account: &str) -> Decimal {
        self.positions
            .iter()
            .filter(|position| position.account == account)
            .filter_map(ValuedPosition::value)
            .sum()
    }
}

pub use holdings::{
    CryptoRow, FundRow, GoldBarRow, GoldSummary, NonFiat, StockRow, TermRow, TermStatus,
    crypto_rows, fund_nav_history, fund_rows, gold_summary, non_fiat, scenario_value, stock_rows,
    term_rows,
};

/// 每克黄金的价格走势，折成计价货币：COMEX 金价按当天汇率换算。
/// 用来在行情页画「实物金兑当前货币」的曲线。没有金价行情时为 `None`。
pub fn gold_per_gram_series(book: &PriceBook, display: Fiat) -> Option<market::Series> {
    let gold = book.series("GC=F")?;
    let per_gram = |value: Decimal, date: NaiveDate, basis: Basis| {
        convert(
            book,
            date,
            basis,
            value / GRAMS_PER_TROY_OUNCE,
            Fiat::Usd,
            display,
        )
    };
    let bars: Vec<market::Bar> = gold
        .bars
        .iter()
        .filter_map(|bar| {
            let at = |value| per_gram(value, bar.date, Basis::SnapshotDate);
            Some(market::Bar {
                date: bar.date,
                open: at(bar.open)?,
                high: at(bar.high)?,
                low: at(bar.low)?,
                close: at(bar.close)?,
            })
        })
        .collect();
    if bars.is_empty() {
        return None;
    }
    let quote = gold.quote.and_then(|quote| {
        per_gram(quote.price, quote.as_of.date_naive(), Basis::Latest).map(|price| market::Quote {
            price,
            as_of: quote.as_of,
        })
    });
    Some(market::Series {
        symbol: "GOLD".to_owned(),
        currency: display.code().to_owned(),
        bars,
        events: Vec::new(),
        quote,
    })
}

/// 某天一克黄金值多少人民币（取该日或之前最近的收盘价）。缺行情时为 `None`。
pub fn gold_cny_per_gram(book: &PriceBook, date: NaiveDate) -> Option<Decimal> {
    let pricer = Pricer {
        book,
        date,
        basis: Basis::SnapshotDate,
    };
    pricer.cny_per_gram_of_gold().map(|(value, _)| value)
}

/// 把一笔金额从一种法币折成另一种。汇率缺失时为 `None`。
pub fn convert(
    book: &PriceBook,
    date: NaiveDate,
    basis: Basis,
    amount: Decimal,
    from: Fiat,
    to: Fiat,
) -> Option<Decimal> {
    if from == to {
        return Some(amount);
    }
    let pricer = Pricer { book, date, basis };
    let (from_rate, _) = pricer.cny_per(from)?;
    let (to_rate, _) = pricer.cny_per(to)?;
    (!to_rate.is_zero()).then(|| amount * from_rate / to_rate)
}

pub use allocation::{
    AllocationDimension, AssetClass, MarketMove, allocation_groups, class_totals, today_movers,
    top_movers,
};
pub use analysis::{Anomaly, Exposure, anomalies, exposures};
pub use calendar::daily_pnl;
pub use dividends::{DividendIncome, DividendRow, dividend_income};
pub use map::{Tile, treemap};
pub use risk::{Drawdown, RiskStats, benchmark_returns, risk_stats};
pub use trends::{
    Breakdown, Candle, Dimension, Milestones, Period, ReviewRow, Slice, breakdown_between,
    breakdown_since, distribution, milestones, review, snapshot_candles, time_weighted_returns,
};

pub use portfolio::{
    AccountTotal, Pnl, account_totals, holding_pnl, instrument_today_pnl, percent_of,
    position_holding_pnl, position_today_pnl, sparkline, today_pnl, unit_prices,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troy_ounce_constant_is_exact() {
        assert_eq!(GRAMS_PER_TROY_OUNCE.to_string(), "31.1034768");
    }
}
