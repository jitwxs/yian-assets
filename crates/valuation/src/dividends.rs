//! 按持仓估算的年股息：近 12 个月每股分红 × 最新一期记录的股数，折成计价货币。

use chrono::NaiveDate;
use ledger::{Fiat, Snapshot};
use market::PriceBook;
use rust_decimal::Decimal;

use crate::{Basis, convert, stock_rows};

/// 一只有分红的股票。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DividendRow {
    pub symbol: String,
    pub quantity: Decimal,
    /// 近 12 个月每股分红之和，交易币种。
    pub per_share: Decimal,
    pub currency: Fiat,
    /// 近 12 个月分红次数。
    pub count: usize,
    pub yield_percent: Option<Decimal>,
    /// 估算的年股息，计价货币。缺汇率时为 `None`。
    pub annual: Option<Decimal>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DividendIncome {
    /// 按年股息从高到低。
    pub rows: Vec<DividendRow>,
    /// 能折算的年股息之和，计价货币。
    pub total: Decimal,
    /// 缺汇率、没计入合计的股票数。
    pub missing: usize,
}

/// `snapshot` 里近 12 个月（截至 `today`）有分红的股票，以及估算的年股息合计。未扣税。
pub fn dividend_income(
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    today: NaiveDate,
) -> DividendIncome {
    let mut income = DividendIncome::default();
    for row in stock_rows(snapshot, book, display) {
        let Some(summary) = market::dividend_summary(book, &row.symbol, today) else {
            continue;
        };
        if summary.count == 0 || row.quantity <= Decimal::ZERO {
            continue;
        }
        let annual = row
            .quantity
            .checked_mul(summary.trailing)
            .and_then(|amount| {
                convert(
                    book,
                    today,
                    Basis::Latest,
                    amount,
                    row.price_currency,
                    display,
                )
            });
        match annual {
            Some(amount) => income.total += amount,
            None => income.missing += 1,
        }
        income.rows.push(DividendRow {
            symbol: row.symbol,
            quantity: row.quantity,
            per_share: summary.trailing,
            currency: row.price_currency,
            count: summary.count,
            yield_percent: summary.yield_percent,
            annual,
        });
    }
    income.rows.sort_by(|a, b| {
        b.annual
            .cmp(&a.annual)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    income
}
