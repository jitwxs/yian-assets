//! 收益日历：每天持仓的行情涨跌。

use std::collections::BTreeMap;

use chrono::{Duration, Local, NaiveDate};
use ledger::{Fiat, Ledger};
use market::{MAX_FALLBACK_DAYS, PriceBook};
use rust_decimal::Decimal;

use crate::portfolio::quote_units;
use crate::{Basis, convert, today_pnl};

/// `from..=to` 每一天的行情收益（计价货币）。没有任何品种当天有行情的日子不出现。
///
/// 和总览的「今日盈亏」同一口径：只算股票、加密货币和黄金的价格涨跌，不含存取款、
/// 现金、定期利息和手填净值的基金；换算用当天汇率。某一天的持仓数量取那天之前
/// 最近一期记录（记录当天还按上一期算，因为记的是当天收盘后的结果）。今天直接用
/// 总览的「今日盈亏」，两处数字一致。
pub fn daily_pnl(
    ledger: &Ledger,
    book: &PriceBook,
    display: Fiat,
    from: NaiveDate,
    to: NaiveDate,
) -> BTreeMap<NaiveDate, Decimal> {
    let today = Local::now().date_naive();
    let mut days = BTreeMap::<NaiveDate, Decimal>::new();
    let snapshots = ledger.snapshots();
    for (index, snapshot) in snapshots.iter().enumerate() {
        // 这一期的持仓管到下一期记录那天（含）。
        let Some(start) = snapshot.date().succ_opt() else {
            continue;
        };
        let start = start.max(from);
        let end = snapshots
            .get(index + 1)
            .map_or(to, |next| next.date().min(to))
            .min(today - Duration::days(1));
        if start > end {
            continue;
        }
        for position in snapshot.positions() {
            let Some((instrument, currency, quantity)) = quote_units(position.holding()) else {
                continue;
            };
            let Some(series) = instrument
                .yahoo_symbol()
                .and_then(|symbol| book.series(&symbol))
            else {
                continue;
            };
            let bars = &series.bars;
            let first = bars.partition_point(|bar| bar.date < start).max(1);
            for pair in bars[first - 1..].windows(2) {
                let (previous, bar) = (&pair[0], &pair[1]);
                if bar.date > end {
                    break;
                }
                // 中间断了太久的行情，涨跌说不清是哪天的，不算。
                if bar.date - previous.date > Duration::days(MAX_FALLBACK_DAYS) {
                    continue;
                }
                let Some(change) = (bar.close - previous.close).checked_mul(quantity) else {
                    continue;
                };
                if let Some(value) = convert(
                    book,
                    bar.date,
                    Basis::SnapshotDate,
                    change,
                    currency,
                    display,
                ) {
                    *days.entry(bar.date).or_default() += value;
                }
            }
        }
    }
    if (from..=to).contains(&today)
        && let Some(latest) = ledger.latest()
    {
        let pnl = today_pnl(latest, book, display);
        if pnl.count > 0 {
            days.insert(today, pnl.amount);
        }
    }
    days
}
