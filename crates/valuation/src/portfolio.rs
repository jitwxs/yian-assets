use std::collections::BTreeMap;

use chrono::{Days, Local, NaiveDate};
use ledger::{Fiat, Holding, Snapshot};
use market::{Instrument, PriceBook};
use rust_decimal::Decimal;

use crate::{Basis, GRAMS_PER_TROY_OUNCE, Pricer, Valuation, change, convert};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pnl {
    pub amount: Decimal,
    pub percent: Option<Decimal>,
    pub count: usize,
}

impl Pnl {
    /// The same change expressed against a whole total (for example net worth) that already
    /// includes it, so the percent reads as "the total moved by this much today".
    pub fn against_total(self, total: Decimal) -> Self {
        let (_, percent) = change(total - self.amount, total);
        Self { percent, ..self }
    }
}

fn sum_pnl(balances: impl Iterator<Item = (Decimal, Decimal)>) -> Pnl {
    let (base, current, count) = balances.fold(
        (Decimal::ZERO, Decimal::ZERO, 0),
        |(base, current, count), (before, after)| (base + before, current + after, count + 1),
    );
    let (amount, percent) = change(base, current);
    Pnl {
        amount,
        percent,
        count,
    }
}

pub(crate) fn quote_units(holding: &Holding) -> Option<(Instrument, Fiat, Decimal)> {
    match holding {
        Holding::Stock(stock) => Some((
            Instrument::Stock(stock.symbol().clone()),
            stock.symbol().trading_currency(),
            stock.quantity(),
        )),
        Holding::Crypto(coin) => Some((
            Instrument::CryptoInUsd(coin.asset()),
            Fiat::Usd,
            coin.amount(),
        )),
        Holding::Gold(_) | Holding::GoldBar(_) => Some((
            Instrument::GoldInUsd,
            Fiat::Usd,
            ledger::primary_amount(holding) / GRAMS_PER_TROY_OUNCE,
        )),
        _ => None,
    }
}

/// 这个代码的最新价是不是 `day` 当天的（实时报价按本地日期，否则看最后一根日线）。
pub(crate) fn quoted_on(book: &PriceBook, symbol: &str, day: NaiveDate) -> bool {
    book.series(symbol).is_some_and(|series| {
        let date = series.quote.as_ref().map_or_else(
            || series.bars.last().map(|bar| bar.date),
            |quote| Some(quote.as_of.with_timezone(&Local).date_naive()),
        );
        date == Some(day)
    })
}

fn daily_balances(
    holding: &Holding,
    book: &PriceBook,
    display: Fiat,
    today: NaiveDate,
) -> Option<(Decimal, Decimal)> {
    let (instrument, currency, quantity) = quote_units(holding)?;
    let symbol = instrument.yahoo_symbol()?;
    let latest = book.latest(&symbol)?;
    if !quoted_on(book, &symbol, today) {
        return None;
    }
    let reference = book.change_reference(&symbol)?;
    let exchange = convert(book, today, Basis::Latest, quantity, currency, display)?;
    Some((reference * exchange, latest.value * exchange))
}

/// Today's return uses only positions with both a current price and an applicable reference.
pub fn today_pnl(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> Pnl {
    let today = Local::now().date_naive();
    sum_pnl(
        snapshot
            .positions()
            .iter()
            .filter_map(|position| daily_balances(position.holding(), book, display, today)),
    )
}

/// Today's change for one position, using the same basis as the account summary.
pub fn position_today_pnl(holding: &Holding, book: &PriceBook, display: Fiat) -> Pnl {
    sum_pnl(daily_balances(holding, book, display, Local::now().date_naive()).into_iter())
}

pub fn percent_of(value: Decimal, total: Decimal) -> Option<Decimal> {
    (total > Decimal::ZERO).then(|| value / total * Decimal::ONE_HUNDRED)
}

pub fn instrument_today_pnl(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    code: &str,
) -> Pnl {
    let today = Local::now().date_naive();
    sum_pnl(snapshot.positions().iter().filter_map(|position| {
        let holding = position.holding();
        let matches = match holding {
            Holding::Stock(stock) => stock.symbol().code() == code,
            Holding::Crypto(coin) => coin.asset().code() == code,
            Holding::Gold(_) | Holding::GoldBar(_) => code == "GOLD",
            _ => false,
        };
        matches
            .then(|| daily_balances(holding, book, display, today))
            .flatten()
    }))
}

fn cost_balances(
    holding: &Holding,
    book: &PriceBook,
    display: Fiat,
    date: NaiveDate,
) -> Option<(Decimal, Decimal)> {
    let (cost, cost_currency, market_value, market_currency) = match holding {
        Holding::Fund(fund) => (fund.total_cost()?, Fiat::Cny, fund.value(), Fiat::Cny),
        Holding::Stock(stock) => (
            stock.total_cost(),
            stock.cost_currency(),
            book.latest(stock.symbol().code())?.value * stock.quantity(),
            stock.symbol().trading_currency(),
        ),
        Holding::Crypto(coin) => {
            let pricer = Pricer {
                book,
                date,
                basis: Basis::Latest,
            };
            (
                coin.total_cost()?,
                coin.cost_currency()?,
                pricer.usd_per_crypto(coin.asset())?.0 * coin.amount(),
                Fiat::Usd,
            )
        }
        Holding::GoldBar(bar) => {
            let (instrument, currency, units) = quote_units(holding)?;
            (
                bar.cost()?,
                Fiat::Cny,
                book.latest(&instrument.yahoo_symbol()?)?.value * units,
                currency,
            )
        }
        _ => return None,
    };
    Some((
        convert(book, date, Basis::Latest, cost, cost_currency, display)?,
        convert(
            book,
            date,
            Basis::Latest,
            market_value,
            market_currency,
            display,
        )?,
    ))
}

/// Holding return excludes unavailable quotes, estimates based solely on cost, and holdings without cost.
pub fn holding_pnl(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> Pnl {
    sum_pnl(
        snapshot.positions().iter().filter_map(|position| {
            cost_balances(position.holding(), book, display, snapshot.date())
        }),
    )
}

pub fn position_holding_pnl(
    holding: &Holding,
    book: &PriceBook,
    display: Fiat,
    date: NaiveDate,
) -> Pnl {
    sum_pnl(cost_balances(holding, book, display, date).into_iter())
}

/// Trading price and comparable unit cost in the instrument's own currency.
pub fn unit_prices(
    holding: &Holding,
    book: &PriceBook,
    date: NaiveDate,
    display: Fiat,
) -> Option<(Fiat, Option<Decimal>, Option<Decimal>)> {
    let latest = |instrument: Instrument| {
        book.latest(&instrument.yahoo_symbol()?)
            .map(|price| price.value)
    };
    let exchange = |value, from, to| convert(book, date, Basis::Latest, value, from, to);
    match holding {
        Holding::Stock(stock) => {
            let currency = stock.symbol().trading_currency();
            let cost = (!stock.quantity().is_zero())
                .then(|| stock.total_cost() / stock.quantity())
                .and_then(|cost| exchange(cost, stock.cost_currency(), currency));
            Some((
                currency,
                latest(Instrument::Stock(stock.symbol().clone())),
                cost,
            ))
        }
        Holding::Crypto(coin) => {
            let pricer = Pricer {
                book,
                date,
                basis: Basis::Latest,
            };
            let cost = coin
                .cost_per_coin()
                .zip(coin.cost_currency())
                .and_then(|(cost, currency)| exchange(cost, currency, Fiat::Usd));
            Some((
                Fiat::Usd,
                pricer.usd_per_crypto(coin.asset()).map(|(price, _)| price),
                cost,
            ))
        }
        Holding::Fund(fund) => Some((
            Fiat::Cny,
            Some(fund.nav()),
            fund.total_cost()
                .filter(|_| !fund.units().is_zero())
                .map(|cost| cost / fund.units()),
        )),
        Holding::Gold(_) | Holding::GoldBar(_) => {
            let price = latest(Instrument::GoldInUsd)
                .and_then(|price| exchange(price / GRAMS_PER_TROY_OUNCE, Fiat::Usd, display));
            let cost = match holding {
                Holding::GoldBar(bar) if !bar.grams().is_zero() => bar
                    .cost()
                    .and_then(|cost| exchange(cost / bar.grams(), Fiat::Cny, display)),
                _ => None,
            };
            Some((display, price, cost))
        }
        _ => None,
    }
}

/// Closing prices in the last N calendar days of the available series, in chronological order.
pub fn sparkline(book: &PriceBook, symbol: &str, days: u64) -> Vec<Decimal> {
    let Some(bars) = book.series(symbol).map(|series| &series.bars) else {
        return Vec::new();
    };
    let Some(latest) = bars.last() else {
        return Vec::new();
    };
    if days == 0 {
        return Vec::new();
    }
    let cutoff = latest
        .date
        .checked_sub_days(Days::new(days - 1))
        .unwrap_or(NaiveDate::MIN);
    bars[bars.partition_point(|bar| bar.date < cutoff)..]
        .iter()
        .map(|bar| bar.close)
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountTotal {
    pub value: Decimal,
    pub change: Option<(Decimal, Option<Decimal>)>,
}

pub fn account_totals(
    snapshot: &Snapshot,
    values: &Valuation,
    previous: Option<&Valuation>,
) -> BTreeMap<String, AccountTotal> {
    let mut totals = BTreeMap::<String, AccountTotal>::new();
    for (position, value) in snapshot.positions().iter().zip(values.positions()) {
        totals
            .entry(position.account().to_owned())
            .or_default()
            .value += value.value().unwrap_or_default();
    }
    if let Some(previous) = previous {
        for (account, total) in &mut totals {
            total.change = Some(change(previous.account_value(account), total.value));
        }
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;
    use market::{Bar, Series};

    #[test]
    fn a_change_against_the_total_uses_the_total_before_the_change() {
        let pnl = Pnl {
            amount: Decimal::from(-10),
            percent: Some(Decimal::from(-50)),
            count: 1,
        };
        let rebased = pnl.against_total(Decimal::from(990));
        assert_eq!(rebased.amount, Decimal::from(-10));
        assert_eq!(rebased.count, 1);
        assert_eq!(rebased.percent, Some(Decimal::from(-1)));
        assert_eq!(pnl.against_total(Decimal::from(-10)).percent, None);
    }

    fn put(book: &mut PriceBook, symbol: &str, last: NaiveDate, previous: i64, current: i64) {
        let bar = |date, value: i64| Bar {
            date,
            open: value.into(),
            high: value.into(),
            low: value.into(),
            close: value.into(),
        };
        book.insert(Series {
            symbol: symbol.to_owned(),
            currency: String::new(),
            events: Vec::new(),
            quote: None,
            bars: vec![bar(last.pred_opt().unwrap(), previous), bar(last, current)],
        });
    }

    #[test]
    fn daily_return_uses_reference_quantity_and_fx_and_ignores_stale_prices() {
        let ledger = ledger::demo::ledger();
        let snapshot = ledger.latest().unwrap();
        let stock = snapshot
            .positions()
            .iter()
            .find_map(|position| match position.holding() {
                Holding::Stock(stock) if stock.symbol().trading_currency() == Fiat::Usd => {
                    Some(stock)
                }
                _ => None,
            })
            .unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let mut book = PriceBook::new();
        put(&mut book, stock.symbol().code(), date, 100, 110);
        put(
            &mut book,
            &Instrument::FiatInCny(Fiat::Usd).yahoo_symbol().unwrap(),
            date,
            7,
            7,
        );
        let holding = Holding::Stock(stock.clone());
        let pnl = sum_pnl(daily_balances(&holding, &book, Fiat::Cny, date).into_iter());
        assert_eq!(pnl.amount, Decimal::from(70) * stock.quantity());
        assert_eq!(pnl.percent, Some(10.into()));
        assert_eq!(pnl.count, 1);
        assert_eq!(
            daily_balances(&holding, &book, Fiat::Cny, date.succ_opt().unwrap()),
            None
        );
        assert_eq!(sparkline(&book, stock.symbol().code(), 1), vec![110.into()]);
        assert!(sparkline(&book, "MISSING", 30).is_empty());
        assert!(sparkline(&book, stock.symbol().code(), 0).is_empty());
    }

    #[test]
    fn holding_return_only_counts_priced_positions_with_cost() {
        let ledger = ledger::demo::ledger();
        let snapshot = ledger.latest().unwrap();
        let book = PriceBook::new();
        // 没有行情：只剩自带净值、记了成本的基金能算收益。
        let pnl = holding_pnl(snapshot, &book, Fiat::Cny);
        let funds = snapshot
            .positions()
            .iter()
            .filter(|p| matches!(p.holding(), Holding::Fund(fund) if fund.total_cost().is_some()))
            .count();
        assert_eq!(pnl.count, funds);
        assert!(pnl.count > 0);
        let crypto = snapshot
            .positions()
            .iter()
            .find(|p| matches!(p.holding(), Holding::Crypto(_)))
            .unwrap();
        assert_eq!(
            cost_balances(crypto.holding(), &book, Fiat::Cny, snapshot.date()),
            None
        );
    }

    #[test]
    fn holding_return_compares_a_live_foreign_stock_price_to_its_recorded_cost() {
        let ledger = ledger::demo::ledger();
        let snapshot = ledger.latest().unwrap();
        let position = snapshot
            .positions()
            .iter()
            .find(|position| {
                matches!(position.holding(), Holding::Stock(stock)
                if stock.symbol().trading_currency() == Fiat::Usd
                    && stock.cost_currency() == Fiat::Usd)
            })
            .unwrap();
        let Holding::Stock(stock) = position.holding() else {
            unreachable!()
        };
        let mut book = PriceBook::new();
        put(&mut book, stock.symbol().code(), snapshot.date(), 100, 110);
        put(
            &mut book,
            &Instrument::FiatInCny(Fiat::Usd).yahoo_symbol().unwrap(),
            snapshot.date(),
            7,
            7,
        );
        let pnl = position_holding_pnl(position.holding(), &book, Fiat::Cny, snapshot.date());
        assert_eq!(pnl.count, 1);
        assert_eq!(
            pnl.amount,
            (stock.quantity() * Decimal::from(110) - stock.total_cost()) * Decimal::from(7)
        );
    }

    #[test]
    fn account_totals_reconcile_with_valuation_and_previous_period() {
        let ledger = ledger::demo::ledger();
        let snapshot = ledger.latest().unwrap();
        let previous = &ledger.snapshots()[ledger.snapshots().len() - 2];
        let value = |s| crate::value_snapshot(s, &PriceBook::new(), Fiat::Cny, Basis::SnapshotDate);
        let current = value(snapshot);
        let previous = value(previous);
        let totals = account_totals(snapshot, &current, Some(&previous));
        assert_eq!(
            totals.values().map(|total| total.value).sum::<Decimal>(),
            current.net_worth()
        );
        for (account, total) in &totals {
            assert_eq!(
                total.change,
                Some(change(
                    previous.account_value(account),
                    current.account_value(account)
                ))
            );
        }
    }
}
