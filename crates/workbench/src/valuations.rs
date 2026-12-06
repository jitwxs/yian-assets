//! 全部记录按快照日估值的结果。账本、行情和计价货币都没变时直接复用，
//! 不在每次重绘（比如鼠标划过图表）时把整个历史重算一遍。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use chrono::{Local, NaiveDate};
use gpui_kit::{App, Global};
use ledger::Fiat;
use rust_decimal::Decimal;
use valuation::{Basis, Point, Valuation};

use crate::{LedgerModel, MarketService, Preferences};

/// 每一期的估值和汇总，按日期升序，与账本里的快照一一对应。
pub(crate) struct History {
    pub valuations: Vec<Valuation>,
    pub points: Vec<Point>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    ledger: u64,
    book: u64,
    currency: Fiat,
}

#[derive(Default)]
struct Cache(RefCell<Option<(Key, Rc<History>)>>);

impl Global for Cache {}

/// 每天的行情收益，从第一期记录到今天。键里多一个日期：过了零点要重算。
#[derive(Default)]
struct DailyCache(RefCell<Option<(DailyKey, Rc<DailyPnl>)>>);

/// 收益日历缓存的键：同历史估值，外加今天的日期。
type DailyKey = (Key, NaiveDate);

/// 每天的行情收益，按日期。
pub(crate) type DailyPnl = BTreeMap<NaiveDate, Decimal>;

impl Global for DailyCache {}

pub(crate) fn install(cx: &mut App) {
    cx.set_global(Cache::default());
    cx.set_global(DailyCache::default());
}

fn key(cx: &App) -> Key {
    Key {
        ledger: LedgerModel::global(cx).read(cx).revision(),
        book: MarketService::global(cx).read(cx).book_revision(),
        currency: Preferences::global(cx).read(cx).currency().fiat(),
    }
}

/// 收益日历的数据：每天持仓的行情涨跌（计价货币），见 [`valuation::daily_pnl`]。
pub(crate) fn daily_pnl(cx: &App) -> Rc<DailyPnl> {
    let today = Local::now().date_naive();
    let key = (key(cx), today);
    let cache = cx.global::<DailyCache>();
    if let Some((cached, days)) = cache.0.borrow().as_ref()
        && *cached == key
    {
        return days.clone();
    }
    let ledger = LedgerModel::global(cx).read(cx).ledger();
    let days = Rc::new(
        ledger
            .snapshots()
            .first()
            .map_or_else(BTreeMap::new, |first| {
                valuation::daily_pnl(
                    ledger,
                    MarketService::global(cx).read(cx).book(),
                    key.0.currency,
                    first.date(),
                    today,
                )
            }),
    );
    *cache.0.borrow_mut() = Some((key, days.clone()));
    days
}

/// 正在看的账本按当前计价货币的估值历史。
pub(crate) fn history(cx: &App) -> Rc<History> {
    let key = key(cx);
    let currency = key.currency;
    let ledger = LedgerModel::global(cx).read(cx);
    let market = MarketService::global(cx).read(cx);
    let cache = cx.global::<Cache>();
    if let Some((cached, history)) = cache.0.borrow().as_ref()
        && *cached == key
    {
        return history.clone();
    }
    let valuations: Vec<Valuation> = ledger
        .ledger()
        .snapshots()
        .iter()
        .map(|snapshot| {
            valuation::value_snapshot(snapshot, market.book(), currency, Basis::SnapshotDate)
        })
        .collect();
    let points = valuations.iter().map(Point::of).collect();
    let history = Rc::new(History { valuations, points });
    *cache.0.borrow_mut() = Some((key, history.clone()));
    history
}
