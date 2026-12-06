//! 高级分析：历史异动、汇率敞口。

use chrono::NaiveDate;
use ledger::{Fiat, Ledger, Snapshot};
use market::PriceBook;
use rust_decimal::Decimal;

use super::{Dimension, Point, distribution};

/// 相邻两期之间变化幅度异常大的一期。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anomaly {
    pub date: NaiveDate,
    pub previous: Decimal,
    pub current: Decimal,
    /// 变化百分比（如 12.5 表示 +12.5%）。
    pub percent: Decimal,
}

/// 变化幅度（绝对值）最大的 `limit` 期。上一期净资产不为正时没有百分比，跳过。
pub fn anomalies(points: &[Point], limit: usize) -> Vec<Anomaly> {
    let mut found: Vec<Anomaly> = points
        .windows(2)
        .filter(|pair| pair[0].net_worth > Decimal::ZERO)
        .map(|pair| Anomaly {
            date: pair[1].date,
            previous: pair[0].net_worth,
            current: pair[1].net_worth,
            percent: (pair[1].net_worth - pair[0].net_worth) / pair[0].net_worth
                * Decimal::ONE_HUNDRED,
        })
        .collect();
    found.sort_by(|a, b| {
        b.percent
            .abs()
            .cmp(&a.percent.abs())
            .then(b.date.cmp(&a.date))
    });
    found.truncate(limit);
    found
}

/// 某个外币的敞口：折合计价货币的价值，和汇率变动 1% 对净资产的影响。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exposure {
    pub currency: Fiat,
    pub value: Decimal,
    pub per_percent: Decimal,
}

/// 以外币计价的资产（现金、定期、股票）的敞口，从大到小。计价货币自己不算。
pub fn exposures(
    ledger: &Ledger,
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
) -> Vec<Exposure> {
    distribution(ledger, snapshot, book, display, Dimension::Currency)
        .into_iter()
        .filter_map(|slice| {
            let currency = Fiat::ALL
                .iter()
                .copied()
                .find(|fiat| fiat.code() == slice.label)?;
            (currency != display).then(|| Exposure {
                currency,
                value: slice.value,
                per_percent: slice.value / Decimal::ONE_HUNDRED,
            })
        })
        .collect()
}
