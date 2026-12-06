//! 趋势页的计算：增减拆解、分布、回顾、里程碑、快照 K 线。

use rust_i18n::t;
use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use ledger::{Fiat, Holding, Ledger, Snapshot};
use market::PriceBook;
use rust_decimal::Decimal;

use super::{Basis, Point, value_snapshot};

/// 一段时间里净资产变化的来源。三者之和等于总变化。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Breakdown {
    /// 账户里余额、数量增加带来的。
    pub increase: Decimal,
    /// 账户里余额、数量减少带来的，取正数。
    pub decrease: Decimal,
    /// 持仓没变，只是价格和汇率变了。
    pub revaluation: Decimal,
}

impl Breakdown {
    /// 总变化，等于期末净资产减期初净资产。
    pub fn total(&self) -> Decimal {
        self.increase - self.decrease + self.revaluation
    }

    fn add(&mut self, other: Breakdown) {
        self.increase += other.increase;
        self.decrease += other.decrease;
        self.revaluation += other.revaluation;
    }
}

/// 相邻两期之间的拆解：上一期的持仓按本期价格重估，差额是估值变化；
/// 其余按账户的涨跌计入增加或减少。
pub fn breakdown_between(
    previous: &Snapshot,
    current: &Snapshot,
    book: &PriceBook,
    display: Fiat,
) -> Breakdown {
    breakdown_with_base(previous, current, book, display).0
}

/// 拆解，以及上一期按它当天价格估出的净资产（这一段收益率的分母）。
fn breakdown_with_base(
    previous: &Snapshot,
    current: &Snapshot,
    book: &PriceBook,
    display: Fiat,
) -> (Breakdown, Decimal) {
    let before = value_snapshot(previous, book, display, Basis::SnapshotDate);
    let held = Snapshot::new(current.date(), previous.positions().to_vec());
    let held = value_snapshot(&held, book, display, Basis::SnapshotDate);
    let now = value_snapshot(current, book, display, Basis::SnapshotDate);

    let mut result = Breakdown {
        revaluation: held.net_worth() - before.net_worth(),
        ..Breakdown::default()
    };
    let mut accounts: Vec<&str> = held
        .positions()
        .iter()
        .chain(now.positions())
        .map(|position| position.account())
        .collect();
    accounts.sort_unstable();
    accounts.dedup();
    for account in accounts {
        let change = now.account_value(account) - held.account_value(account);
        if change.is_sign_negative() {
            result.decrease -= change;
        } else {
            result.increase += change;
        }
    }
    (result, before.net_worth())
}

/// `from` 之后（含）所有相邻两期的拆解之和。
pub fn breakdown_since(
    ledger: &Ledger,
    book: &PriceBook,
    display: Fiat,
    from: NaiveDate,
) -> Breakdown {
    let mut total = Breakdown::default();
    for pair in ledger.snapshots().windows(2) {
        if pair[0].date() >= from {
            total.add(breakdown_between(&pair[0], &pair[1], book, display));
        }
    }
    total
}

/// 从 `start` 当天或之后的第一期起，时间加权的累计收益率（百分比）。
///
/// 每段收益率 = 这段的估值变化 ÷ 上一期净资产，逐段连乘，存取款不影响结果。
/// 上一期净资产不为正的那一段没有意义，按 0 计。
pub fn time_weighted_returns(
    ledger: &Ledger,
    book: &PriceBook,
    display: Fiat,
    start: NaiveDate,
) -> Vec<(NaiveDate, Decimal)> {
    let snapshots = ledger.snapshots();
    let first = snapshots.partition_point(|snapshot| snapshot.date() < start);
    let Some(head) = snapshots.get(first) else {
        return Vec::new();
    };
    let mut growth = Decimal::ONE;
    let mut returns = vec![(head.date(), Decimal::ZERO)];
    for pair in snapshots[first..].windows(2) {
        let (parts, base) = breakdown_with_base(&pair[0], &pair[1], book, display);
        if base > Decimal::ZERO
            && let Some(next) = (parts.revaluation / base + Decimal::ONE)
                .checked_mul(growth)
                .filter(|next| !next.is_sign_negative())
        {
            growth = next;
        }
        returns.push((
            pair[1].date(),
            (growth - Decimal::ONE) * Decimal::ONE_HUNDRED,
        ));
    }
    returns
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Category,
    Kind,
    Region,
    Asset,
    Currency,
}

impl Dimension {
    pub const ALL: [Dimension; 5] = [
        Self::Category,
        Self::Kind,
        Self::Region,
        Self::Asset,
        Self::Currency,
    ];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Category => t!("dimension.category"),
            Self::Kind => t!("dimension.kind"),
            Self::Region => t!("dimension.region"),
            Self::Asset => t!("dimension.asset"),
            Self::Currency => t!("dimension.currency"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    pub label: String,
    pub value: Decimal,
}

pub(crate) fn asset_class(holding: &Holding) -> std::borrow::Cow<'static, str> {
    match holding {
        Holding::Fiat(_) | Holding::TermDeposit(_) => t!("asset.fiat"),
        Holding::Stock(_) => t!("asset.securities"),
        Holding::Fund(_) => t!("asset.fund"),
        Holding::Gold(_) | Holding::GoldBar(_) => t!("gold"),
        Holding::Crypto(_) => t!("asset.crypto"),
    }
}

fn currency_label(holding: &Holding) -> String {
    match holding {
        Holding::Fiat(balance) => balance.currency().code().to_owned(),
        Holding::TermDeposit(deposit) => deposit.currency().code().to_owned(),
        Holding::Fund(_) => Fiat::Cny.code().to_owned(),
        Holding::Stock(stock) => stock.symbol().trading_currency().code().to_owned(),
        Holding::Crypto(balance) => balance.asset().code().to_owned(),
        Holding::Gold(_) | Holding::GoldBar(_) => t!("gold").to_string(),
    }
}

/// 资产分布。只统计价值为正的持仓（负债不在饼里），从大到小。
pub fn distribution(
    ledger: &Ledger,
    snapshot: &Snapshot,
    book: &PriceBook,
    display: Fiat,
    dimension: Dimension,
) -> Vec<Slice> {
    let valuation = value_snapshot(snapshot, book, display, Basis::SnapshotDate);
    let mut totals: BTreeMap<String, Decimal> = BTreeMap::new();
    for (position, valued) in snapshot.positions().iter().zip(valuation.positions()) {
        let Some(value) = valued
            .value()
            .filter(|value| value.is_sign_positive() && !value.is_zero())
        else {
            continue;
        };
        let account = ledger.account(position.account());
        let label = match dimension {
            Dimension::Category => account
                .map_or(t!("unknown"), |account| account.category().label())
                .into_owned(),
            Dimension::Kind => account
                .map_or(t!("unknown"), |account| account.kind().label())
                .into_owned(),
            Dimension::Region => account
                .map_or(t!("unknown"), |account| account.region().label())
                .into_owned(),
            Dimension::Asset => asset_class(position.holding()).into_owned(),
            Dimension::Currency => currency_label(position.holding()),
        };
        *totals.entry(label).or_default() += value;
    }
    let mut slices: Vec<Slice> = totals
        .into_iter()
        .map(|(label, value)| Slice { label, value })
        .collect();
    slices.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.label.cmp(&b.label)));
    slices
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Year,
    Month,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRow {
    /// `2026` 或 `2026-11`。
    pub label: String,
    pub start: Decimal,
    pub end: Decimal,
    pub change: Decimal,
    pub percent: Option<Decimal>,
    pub points: Vec<Decimal>,
}

/// 年度或月度回顾，最近的在前。期初取上一个周期的最后一期；没有上一期就取本周期第一期。
pub fn review(points: &[Point], period: Period) -> Vec<ReviewRow> {
    let key = |date: NaiveDate| match period {
        Period::Year => format!("{}", date.year()),
        Period::Month => format!("{}-{:02}", date.year(), date.month()),
    };
    let mut rows: Vec<ReviewRow> = Vec::new();
    let mut previous_end: Option<Decimal> = None;
    let mut index = 0;
    while index < points.len() {
        let label = key(points[index].date);
        let first = index;
        while index < points.len() && key(points[index].date) == label {
            index += 1;
        }
        let end = points[index - 1].net_worth;
        let start = previous_end.unwrap_or(points[first].net_worth);
        let change = end - start;
        rows.push(ReviewRow {
            label,
            start,
            end,
            change,
            percent: (start > Decimal::ZERO).then(|| change / start * Decimal::ONE_HUNDRED),
            points: points[first..index]
                .iter()
                .map(|point| point.net_worth)
                .collect(),
        });
        previous_end = Some(end);
    }
    rows.reverse();
    rows
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Milestones {
    /// 已达成的最高几级，从低到高。
    pub achieved: Vec<Decimal>,
    pub next: Decimal,
    /// 向下一级前进的比例，0 到 100。
    pub progress: Decimal,
}

/// 自适应阶梯：10 万起，按 1、2、5 的倍数逐级放大。最多返回最近三级已达成的。
pub fn milestones(net_worth: Decimal) -> Milestones {
    let mut ladder: Vec<Decimal> = Vec::new();
    let mut base = Decimal::from(100_000);
    while ladder.last().is_none_or(|last| *last <= net_worth) {
        for factor in [1, 2, 5] {
            ladder.push(base * Decimal::from(factor));
        }
        base *= Decimal::from(10);
    }
    let next_index = ladder
        .iter()
        .position(|step| *step > net_worth)
        .expect("the ladder passes net worth");
    let next = ladder[next_index];
    let floor = if next_index == 0 {
        Decimal::ZERO
    } else {
        ladder[next_index - 1]
    };
    let achieved = ladder[next_index.saturating_sub(3)..next_index].to_vec();
    let progress = ((net_worth - floor) / (next - floor) * Decimal::ONE_HUNDRED)
        .max(Decimal::ZERO)
        .min(Decimal::ONE_HUNDRED);
    Milestones {
        achieved,
        next,
        progress,
    }
}

/// 快照序列的 K 线。每根表示相邻两期：开盘是上一期净资产，收盘是本期，高低取两者极值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candle {
    pub date: NaiveDate,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
}

/// 把净资产序列转成 K 线；超过 `max` 根就按区间合并。
pub fn snapshot_candles(points: &[Point], max: usize) -> Vec<Candle> {
    let candles: Vec<Candle> = points
        .windows(2)
        .map(|pair| Candle {
            date: pair[1].date,
            open: pair[0].net_worth,
            high: pair[0].net_worth.max(pair[1].net_worth),
            low: pair[0].net_worth.min(pair[1].net_worth),
            close: pair[1].net_worth,
        })
        .collect();
    if max == 0 || candles.len() <= max {
        return candles;
    }
    let group = candles.len().div_ceil(max);
    candles
        .chunks(group)
        .map(|chunk| Candle {
            date: chunk[chunk.len() - 1].date,
            open: chunk[0].open,
            high: chunk
                .iter()
                .map(|candle| candle.high)
                .max()
                .expect("a chunk is never empty"),
            low: chunk
                .iter()
                .map(|candle| candle.low)
                .min()
                .expect("a chunk is never empty"),
            close: chunk[chunk.len() - 1].close,
        })
        .collect()
}
