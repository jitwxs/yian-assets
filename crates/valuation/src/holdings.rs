//! 持仓页的汇总：把最新一期的持仓跨账户合并，再折成计价货币。

use std::collections::BTreeMap;

use chrono::NaiveDate;
use ledger::{Crypto, Fiat, Holding, Snapshot};
use market::PriceBook;
use rust_decimal::Decimal;

use super::{Basis, Pricer, convert};

/// 距离到期多少天内算「即将到期」。
pub const SOON_DAYS: i64 = 30;

fn percent(part: Decimal, whole: Decimal) -> Option<Decimal> {
    (!whole.is_zero()).then(|| part / whole * Decimal::ONE_HUNDRED)
}

/// 非法币资产的合计，用来算占比。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NonFiat {
    pub stocks: Decimal,
    pub crypto: Decimal,
    pub gold: Decimal,
    pub funds: Decimal,
}

impl NonFiat {
    pub fn total(&self) -> Decimal {
        self.stocks + self.crypto + self.gold + self.funds
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockRow {
    pub symbol: String,
    pub quantity: Decimal,
    /// 总成本，折成计价货币。成本币种的汇率缺失时为 `None`。
    pub cost: Option<Decimal>,
    /// 现价，交易币种。
    pub price: Option<Decimal>,
    pub price_currency: Fiat,
    /// 最新价相对前一交易日收盘的涨跌百分比。
    pub change_percent: Option<Decimal>,
    pub value: Option<Decimal>,
    pub profit: Option<Decimal>,
    pub profit_percent: Option<Decimal>,
    /// 占非法币资产的百分比。
    pub share: Option<Decimal>,
    /// 各账户的持有数量。
    pub accounts: Vec<(String, Decimal)>,
}

impl StockRow {
    /// 折成计价货币的均价。
    pub fn average_cost(&self) -> Option<Decimal> {
        let cost = self.cost?;
        (!self.quantity.is_zero()).then(|| cost / self.quantity)
    }
}

fn latest_pricer<'a>(book: &'a PriceBook, snapshot: &Snapshot) -> Pricer<'a> {
    Pricer {
        book,
        date: snapshot.date(),
        basis: Basis::Latest,
    }
}

/// 按代码合并的股票，市值从大到小（没有市值的排最后）。
pub fn stock_rows(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> Vec<StockRow> {
    let mut merged: BTreeMap<String, StockRow> = BTreeMap::new();
    let mut costs: BTreeMap<String, Option<Decimal>> = BTreeMap::new();
    for position in snapshot.positions() {
        let Holding::Stock(stock) = position.holding() else {
            continue;
        };
        let code = stock.symbol().code().to_owned();
        let cost = convert(
            book,
            snapshot.date(),
            Basis::Latest,
            stock.total_cost(),
            stock.cost_currency(),
            display,
        );
        let entry = merged.entry(code.clone()).or_insert_with(|| StockRow {
            symbol: code.clone(),
            quantity: Decimal::ZERO,
            cost: None,
            price: None,
            price_currency: stock.symbol().trading_currency(),
            change_percent: None,
            value: None,
            profit: None,
            profit_percent: None,
            share: None,
            accounts: Vec::new(),
        });
        entry.quantity += stock.quantity();
        entry
            .accounts
            .push((position.account().to_owned(), stock.quantity()));
        let known = costs.entry(code).or_insert(Some(Decimal::ZERO));
        *known = known.zip(cost).map(|(sum, cost)| sum + cost);
    }

    let pricer = latest_pricer(book, snapshot);
    let non_fiat_total = non_fiat(snapshot, book, display).total();
    let mut rows: Vec<StockRow> = merged
        .into_values()
        .map(|mut row| {
            row.cost = costs.get(&row.symbol).copied().flatten();
            let price = book.latest(&row.symbol).map(|price| price.value);
            row.price = price;
            row.change_percent = book.change_percent(&row.symbol);
            row.value = price.and_then(|price| {
                convert(
                    book,
                    snapshot.date(),
                    pricer.basis,
                    row.quantity * price,
                    row.price_currency,
                    display,
                )
            });
            row.profit = row.value.zip(row.cost).map(|(value, cost)| value - cost);
            row.profit_percent = row
                .profit
                .zip(row.cost)
                .and_then(|(profit, cost)| percent(profit, cost));
            row.share = row.value.and_then(|value| percent(value, non_fiat_total));
            row
        })
        .collect();
    rows.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.symbol.cmp(&b.symbol)));
    rows
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CryptoRow {
    pub asset: Crypto,
    pub amount: Decimal,
    /// 合并后的总成本，折成计价货币。任一账户的成本或汇率缺失时为 None。
    pub cost: Option<Decimal>,
    pub value: Option<Decimal>,
    pub profit: Option<Decimal>,
    pub profit_percent: Option<Decimal>,
    pub share: Option<Decimal>,
    pub accounts: Vec<(String, Decimal)>,
}

impl CryptoRow {
    /// 折成计价货币的均价。
    pub fn average_cost(&self) -> Option<Decimal> {
        let cost = self.cost?;
        (!self.amount.is_zero()).then(|| cost / self.amount)
    }
}

/// 按币种合并的加密货币，市值从大到小。
pub fn crypto_rows(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> Vec<CryptoRow> {
    let mut merged: BTreeMap<Crypto, CryptoRow> = BTreeMap::new();
    for position in snapshot.positions() {
        let Holding::Crypto(balance) = position.holding() else {
            continue;
        };
        let entry = merged.entry(balance.asset()).or_insert_with(|| CryptoRow {
            asset: balance.asset(),
            amount: Decimal::ZERO,
            cost: Some(Decimal::ZERO),
            value: None,
            profit: None,
            profit_percent: None,
            share: None,
            accounts: Vec::new(),
        });
        entry.amount += balance.amount();
        let cost =
            balance
                .total_cost()
                .zip(balance.cost_currency())
                .and_then(|(cost, currency)| {
                    convert(
                        book,
                        snapshot.date(),
                        Basis::Latest,
                        cost,
                        currency,
                        display,
                    )
                });
        entry.cost = entry.cost.zip(cost).map(|(sum, cost)| sum + cost);
        entry
            .accounts
            .push((position.account().to_owned(), balance.amount()));
    }

    let pricer = latest_pricer(book, snapshot);
    let non_fiat_total = non_fiat(snapshot, book, display).total();
    let mut rows: Vec<CryptoRow> = merged
        .into_values()
        .map(|mut row| {
            let usd = pricer
                .usd_per_crypto(row.asset)
                .map(|(price, _)| row.amount * price);
            row.value = usd.and_then(|usd| {
                convert(book, snapshot.date(), pricer.basis, usd, Fiat::Usd, display)
            });
            row.profit = row.value.zip(row.cost).map(|(value, cost)| value - cost);
            row.profit_percent = row
                .profit
                .zip(row.cost)
                .and_then(|(profit, cost)| percent(profit, cost));
            row.share = row.value.and_then(|value| percent(value, non_fiat_total));
            row
        })
        .collect();
    rows.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.asset.cmp(&b.asset)));
    rows
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoldBarRow {
    pub account: String,
    pub name: String,
    pub grams: Decimal,
    /// 成本，折成计价货币。
    pub cost: Option<Decimal>,
    pub value: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoldSummary {
    pub bars: Vec<GoldBarRow>,
    /// 以克数记录的黄金（不是逐件的）。
    pub balance_grams: Decimal,
    pub total_grams: Decimal,
    pub value: Option<Decimal>,
    /// 现在的金价，美元每盎司。
    pub usd_per_ounce: Option<Decimal>,
}

pub fn gold_summary(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> GoldSummary {
    let pricer = latest_pricer(book, snapshot);
    let per_gram = pricer
        .cny_per_gram_of_gold()
        .and_then(|(cny, _)| convert(book, snapshot.date(), pricer.basis, cny, Fiat::Cny, display));
    let usd_per_ounce = pricer
        .price(&market::Instrument::GoldInUsd)
        .map(|price| price.value);

    let mut bars = Vec::new();
    let mut balance_grams = Decimal::ZERO;
    for position in snapshot.positions() {
        match position.holding() {
            Holding::GoldBar(bar) => bars.push(GoldBarRow {
                account: position.account().to_owned(),
                name: bar.name().to_owned(),
                grams: bar.grams(),
                cost: bar.cost().and_then(|cost| {
                    convert(
                        book,
                        snapshot.date(),
                        pricer.basis,
                        cost,
                        Fiat::Cny,
                        display,
                    )
                }),
                value: per_gram.map(|per_gram| bar.grams() * per_gram),
            }),
            Holding::Gold(balance) => balance_grams += balance.grams(),
            _ => {}
        }
    }
    let total_grams = balance_grams + bars.iter().map(|bar| bar.grams).sum::<Decimal>();
    GoldSummary {
        bars,
        balance_grams,
        total_grams,
        value: per_gram.map(|per_gram| total_grams * per_gram),
        usd_per_ounce,
    }
}

/// 假设金价是 `usd_per_ounce` 时，`grams` 克黄金值多少计价货币。
pub fn scenario_value(
    grams: Decimal,
    usd_per_ounce: Decimal,
    book: &PriceBook,
    date: NaiveDate,
    display: Fiat,
) -> Option<Decimal> {
    let usd = grams * usd_per_ounce / crate::GRAMS_PER_TROY_OUNCE;
    convert(book, date, Basis::Latest, usd, Fiat::Usd, display)
}

/// 股票、加密货币、黄金各自的估值合计，用来算占比。取不到价的不计入。
pub fn non_fiat(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> NonFiat {
    let valuation = super::value_snapshot(snapshot, book, display, Basis::Latest);
    let mut total = NonFiat::default();
    for (position, valued) in snapshot.positions().iter().zip(valuation.positions()) {
        let Some(value) = valued.value() else {
            continue;
        };
        match position.holding() {
            Holding::Stock(_) => total.stocks += value,
            Holding::Fund(_) => total.funds += value,
            Holding::Crypto(_) => total.crypto += value,
            Holding::Gold(_) | Holding::GoldBar(_) => total.gold += value,
            _ => {}
        }
    }
    total
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermStatus {
    Active,
    /// 30 天内到期。
    Soon,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermRow {
    pub account: String,
    pub name: String,
    pub amount: Decimal,
    pub currency: Fiat,
    pub maturity: NaiveDate,
    pub days_left: i64,
    pub status: TermStatus,
    /// 持有到期的收益，本金币种，按年化和起止日期算。缺年化或开始日时为空。
    pub expected_return: Option<Decimal>,
    pub value: Option<Decimal>,
}

/// 定期，按到期日从近到远。
pub fn term_rows(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    today: NaiveDate,
) -> Vec<TermRow> {
    let mut rows: Vec<TermRow> = snapshot
        .positions()
        .iter()
        .filter_map(|position| {
            let Holding::TermDeposit(deposit) = position.holding() else {
                return None;
            };
            let days_left = (deposit.maturity_date() - today).num_days();
            Some(TermRow {
                account: position.account().to_owned(),
                name: deposit.name().to_owned(),
                amount: deposit.amount(),
                currency: deposit.currency(),
                maturity: deposit.maturity_date(),
                days_left,
                status: if days_left < 0 {
                    TermStatus::Expired
                } else if days_left <= SOON_DAYS {
                    TermStatus::Soon
                } else {
                    TermStatus::Active
                },
                expected_return: deposit.expected_return(),
                value: convert(
                    book,
                    snapshot.date(),
                    Basis::Latest,
                    deposit.amount(),
                    deposit.currency(),
                    display,
                ),
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        a.maturity
            .cmp(&b.maturity)
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

/// 一只基金，按代码合并各账户。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundRow {
    pub code: String,
    pub name: String,
    pub units: Decimal,
    /// 录入时的净值，以及它的日期。多个账户的净值不同时取日期最新的那条。
    pub nav: Decimal,
    pub nav_date: Option<chrono::NaiveDate>,
    /// 折成计价货币的市值。
    pub value: Option<Decimal>,
    /// 折成计价货币的总成本。只要有一条没填成本，就整体视为未知。
    pub cost: Option<Decimal>,
    pub accounts: Vec<(String, Decimal)>,
}

impl FundRow {
    pub fn profit(&self) -> Option<Decimal> {
        Some(self.value? - self.cost?)
    }
}

/// 最新一期的基金，市值从大到小。
pub fn fund_rows(snapshot: &Snapshot, book: &PriceBook, display: Fiat) -> Vec<FundRow> {
    let to_display = |amount: Decimal| {
        super::convert(
            book,
            snapshot.date(),
            Basis::Latest,
            amount,
            Fiat::Cny,
            display,
        )
    };
    let mut rows: Vec<FundRow> = Vec::new();
    for position in snapshot.positions() {
        let Holding::Fund(fund) = position.holding() else {
            continue;
        };
        let value = to_display(fund.value());
        let cost = fund.total_cost().and_then(to_display);
        match rows.iter_mut().find(|row| row.code == fund.code()) {
            Some(row) => {
                row.units += fund.units();
                row.value = row.value.zip(value).map(|(a, b)| a + b);
                row.cost = row.cost.zip(cost).map(|(a, b)| a + b);
                if fund.nav_date() > row.nav_date {
                    row.nav = fund.nav();
                    row.nav_date = fund.nav_date();
                }
                row.accounts
                    .push((position.account().to_owned(), fund.units()));
            }
            None => rows.push(FundRow {
                code: fund.code().to_owned(),
                name: fund.name().to_owned(),
                units: fund.units(),
                nav: fund.nav(),
                nav_date: fund.nav_date(),
                value,
                cost,
                accounts: vec![(position.account().to_owned(), fund.units())],
            }),
        }
    }
    rows.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.code.cmp(&b.code)));
    rows
}

/// Prefer the latest recorded NAV when several records refer to the same NAV date.
pub fn fund_nav_history(ledger: &ledger::Ledger, code: &str) -> Vec<(chrono::NaiveDate, Decimal)> {
    let mut points = BTreeMap::new();
    for snapshot in ledger.snapshots() {
        for position in snapshot.positions() {
            if let Holding::Fund(fund) = position.holding()
                && fund.code() == code
            {
                points.insert(fund.nav_date().unwrap_or(snapshot.date()), fund.nav());
            }
        }
    }
    points.into_iter().collect()
}
