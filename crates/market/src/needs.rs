use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use ledger::{Fiat, Ledger};

use crate::{Instrument, MAX_FALLBACK_DAYS, instruments_for};

/// 需要从行情源取的一段日线。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub symbol: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// 给整本账本估值（含按最新价估算的实时市值）需要哪些品种、哪段日期。
///
/// 每个品种从它第一次被用到的快照日往前留出回退窗口；
/// 最新一期用到的品种还要覆盖到 `today`，用来取实时报价。
pub fn needs(ledger: &Ledger, display: Fiat, today: NaiveDate) -> Vec<Need> {
    let mut ranges: BTreeMap<String, (NaiveDate, NaiveDate)> = BTreeMap::new();
    let latest = ledger.latest().map(|snapshot| snapshot.date());

    let mut note = |instrument: &Instrument, date: NaiveDate, live: bool| {
        let Some(symbol) = instrument.yahoo_symbol() else {
            return;
        };
        let to = if live { date.max(today) } else { date };
        ranges
            .entry(symbol)
            .and_modify(|(first, last)| {
                *first = (*first).min(date);
                *last = (*last).max(to);
            })
            .or_insert((date, to));
    };

    for snapshot in ledger.snapshots() {
        let live = Some(snapshot.date()) == latest;
        for position in snapshot.positions() {
            for instrument in instruments_for(position.holding()) {
                note(&instrument, snapshot.date(), live);
            }
        }
    }
    // 计价货币的汇率对每一期都要用。
    if let (Some(first), Some(last)) = (ledger.snapshots().first(), ledger.latest()) {
        let instrument = Instrument::FiatInCny(display);
        note(&instrument, first.date(), false);
        note(&instrument, last.date(), true);
    }

    ranges
        .into_iter()
        .map(|(symbol, (first, last))| Need {
            symbol,
            from: first - Duration::days(MAX_FALLBACK_DAYS),
            to: last,
        })
        .collect()
}
