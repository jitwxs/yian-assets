use rust_i18n::t;
use std::collections::{BTreeMap, BTreeSet};

use chrono::{Local, NaiveDate};
use ledger::{Fiat, Holding, Snapshot};
use market::{Instrument, PriceBook};
use rust_decimal::Decimal;

use crate::Valuation;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum AssetClass {
    Cash,
    Term,
    Stock,
    Fund,
    Crypto,
    Gold,
    Liability,
}

impl AssetClass {
    pub fn key(self) -> &'static str {
        match self {
            Self::Cash => "cash",
            Self::Term => "term",
            Self::Stock => "stock",
            Self::Fund => "fund",
            Self::Crypto => "crypto",
            Self::Gold => "gold",
            Self::Liability => "liability",
        }
    }
}

impl From<&Holding> for AssetClass {
    fn from(holding: &Holding) -> Self {
        match holding {
            Holding::Fiat(balance) if balance.amount() < Decimal::ZERO => Self::Liability,
            Holding::Fiat(_) => Self::Cash,
            Holding::TermDeposit(_) => Self::Term,
            Holding::Stock(_) => Self::Stock,
            Holding::Fund(_) => Self::Fund,
            Holding::Crypto(_) => Self::Crypto,
            Holding::Gold(_) | Holding::GoldBar(_) => Self::Gold,
        }
    }
}

/// Sums valued positions from the same record by class.
pub fn class_totals(snapshot: &Snapshot, valuation: &Valuation) -> BTreeMap<AssetClass, Decimal> {
    let mut totals = BTreeMap::new();
    for (position, value) in snapshot.positions().iter().zip(valuation.positions()) {
        if let Some(value) = value.value() {
            *totals.entry(position.holding().into()).or_default() += value;
        }
    }
    totals
}

#[derive(Debug, PartialEq, Eq)]
pub struct MarketMove {
    pub code: String,
    pub price: Decimal,
    pub currency: Fiat,
    pub percent: Decimal,
}

/// Held instruments ranked by absolute daily price change, with duplicate holdings removed.
pub fn top_movers(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    n: usize,
) -> Vec<MarketMove> {
    movers(snapshot, book, display, n, None)
}

/// 和 [`top_movers`] 一样，但只取今天有行情的品种（周末、休市的股票不算「今日」涨跌），
/// 与 [`crate::today_pnl`] 口径一致。
pub fn today_movers(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    n: usize,
) -> Vec<MarketMove> {
    movers(snapshot, book, display, n, Some(Local::now().date_naive()))
}

fn movers(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    n: usize,
    today: Option<NaiveDate>,
) -> Vec<MarketMove> {
    let fresh =
        |symbol: &str| today.is_none_or(|day| crate::portfolio::quoted_on(book, symbol, day));
    let mut seen = BTreeSet::new();
    let mut ranked = Vec::new();
    for position in snapshot.positions() {
        let (code, instrument, currency) = match position.holding() {
            Holding::Stock(stock) => (
                stock.symbol().code(),
                Instrument::Stock(stock.symbol().clone()),
                stock.symbol().trading_currency(),
            ),
            Holding::Crypto(coin) => (
                coin.asset().code(),
                Instrument::CryptoInUsd(coin.asset()),
                Fiat::Usd,
            ),
            Holding::Gold(_) | Holding::GoldBar(_) => {
                if seen.insert("GOLD".to_owned())
                    && Instrument::GoldInUsd
                        .yahoo_symbol()
                        .is_some_and(|symbol| fresh(&symbol))
                    && let Some(series) = crate::gold_per_gram_series(book, display)
                {
                    let mut gold = PriceBook::new();
                    gold.insert(series);
                    if let Some(mover) = market_move("GOLD", display, "GOLD", &gold) {
                        ranked.push(mover);
                    }
                }
                continue;
            }
            _ => continue,
        };
        let Some(symbol) = instrument.yahoo_symbol() else {
            continue;
        };
        if !seen.insert(symbol.clone()) || !fresh(&symbol) {
            continue;
        }
        if let Some(mover) = market_move(code, currency, &symbol, book) {
            ranked.push(mover);
        }
    }
    ranked.sort_by(|a, b| {
        b.percent
            .abs()
            .cmp(&a.percent.abs())
            .then_with(|| a.code.cmp(&b.code))
    });
    ranked.truncate(n);
    ranked
}

fn market_move(code: &str, currency: Fiat, symbol: &str, book: &PriceBook) -> Option<MarketMove> {
    Some(MarketMove {
        code: code.to_owned(),
        price: book.latest(symbol)?.value,
        currency,
        percent: book.change_percent(symbol)?,
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AllocationDimension {
    #[default]
    Class,
    Account,
    Currency,
    Region,
}

pub fn allocation_groups(
    ledger: &ledger::Ledger,
    snapshot: &Snapshot,
    values: &Valuation,
    dimension: AllocationDimension,
    class_label: impl Fn(AssetClass) -> String,
) -> BTreeMap<String, BTreeMap<AssetClass, Decimal>> {
    let mut groups: BTreeMap<String, BTreeMap<AssetClass, Decimal>> = BTreeMap::new();
    for (position, valued) in snapshot.positions().iter().zip(values.positions()) {
        let Some(value) = valued.value().filter(|v| *v > Decimal::ZERO) else {
            continue;
        };
        let holding = position.holding();
        let class = AssetClass::from(holding);
        let label = match dimension {
            AllocationDimension::Class => class_label(class),
            AllocationDimension::Account => position.account().to_owned(),
            AllocationDimension::Region => ledger
                .account(position.account())
                .map_or(t!("unclassified"), |account| account.region().label())
                .into_owned(),
            AllocationDimension::Currency => match holding {
                Holding::Fiat(balance) => balance.currency().code(),
                Holding::TermDeposit(term) => term.currency().code(),
                Holding::Stock(stock) => stock.symbol().trading_currency().code(),
                Holding::Fund(_) => Fiat::Cny.code(),
                Holding::Crypto(_) | Holding::Gold(_) | Holding::GoldBar(_) => Fiat::Usd.code(),
            }
            .to_owned(),
        };
        *groups.entry(label).or_default().entry(class).or_default() += value;
    }
    groups
}
