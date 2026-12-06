//! 收益与风险：年化收益、年化波动、最大回撤、夏普比率，以及基准指数的同期走势。
//!
//! 输入是按记录期排列的累计收益率，期与期间隔不等，统计量按实际天数折算。
//! 只用于展示，用 `f64` 计算。

use chrono::NaiveDate;
use market::PriceBook;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};

/// 一年按多少天折算。
const DAYS_PER_YEAR: f64 = 365.25;
/// 区间短于这么多天时不折算年化，免得几周的涨跌被放大成离谱的年化数。
pub const MIN_ANNUALIZED_DAYS: i64 = 180;

/// 一次最大回撤：从高点到低点跌了多少（正的百分比），以及是否已经涨回高点。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawdown {
    pub percent: f64,
    pub peak: NaiveDate,
    pub trough: NaiveDate,
    /// 第一次回到前高的日期；还没回到就是 `None`。
    pub recovered: Option<NaiveDate>,
}

/// 一段累计收益率的统计。百分比都以百为单位，例如 12.5 表示 12.5%。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiskStats {
    pub total_return: f64,
    /// 区间不少于 [`MIN_ANNUALIZED_DAYS`] 天才有。
    pub annualized_return: Option<f64>,
    /// 至少三段才有。
    pub volatility: Option<f64>,
    /// 年化收益 ÷ 年化波动，无风险利率按 0。
    pub sharpe: Option<f64>,
    /// 一直没有回落时为 `None`。
    pub max_drawdown: Option<Drawdown>,
}

/// 累计收益率（百分比）序列的统计。少于两个点，或净值跌到 0 以下时没有结果。
pub fn risk_stats(returns: &[(NaiveDate, Decimal)]) -> Option<RiskStats> {
    let levels: Vec<(NaiveDate, f64)> = returns
        .iter()
        .map(|(date, percent)| (*date, 1.0 + percent.to_f64().unwrap_or(f64::NAN) / 100.0))
        .collect();
    if levels.len() < 2
        || levels
            .iter()
            .any(|(_, level)| level.is_nan() || *level <= 0.0)
    {
        return None;
    }
    let (first_date, first) = levels[0];
    let (last_date, last) = levels[levels.len() - 1];
    let growth = last / first;
    let days = (last_date - first_date).num_days();
    let annualized_return = (days >= MIN_ANNUALIZED_DAYS)
        .then(|| (growth.powf(DAYS_PER_YEAR / days as f64) - 1.0) * 100.0);

    // 间隔不等的对数收益：先估每天的漂移，再按每段天数归一化残差。
    let steps: Vec<(f64, f64)> = levels
        .windows(2)
        .filter_map(|pair| {
            let days = (pair[1].0 - pair[0].0).num_days();
            (days > 0).then(|| ((pair[1].1 / pair[0].1).ln(), days as f64))
        })
        .collect();
    let volatility = (steps.len() >= 3).then(|| {
        let total_days: f64 = steps.iter().map(|(_, days)| days).sum();
        let drift = steps.iter().map(|(log, _)| log).sum::<f64>() / total_days;
        let variance = steps
            .iter()
            .map(|(log, days)| (log - drift * days).powi(2) / days)
            .sum::<f64>()
            / (steps.len() - 1) as f64;
        (variance * DAYS_PER_YEAR).sqrt() * 100.0
    });
    let sharpe = annualized_return
        .zip(volatility)
        .filter(|(_, volatility)| *volatility > 0.0)
        .map(|(annual, volatility)| annual / volatility);

    Some(RiskStats {
        total_return: (growth - 1.0) * 100.0,
        annualized_return,
        volatility,
        sharpe,
        max_drawdown: max_drawdown(&levels),
    })
}

fn max_drawdown(levels: &[(NaiveDate, f64)]) -> Option<Drawdown> {
    let mut peak = levels[0];
    let mut worst: Option<Drawdown> = None;
    let mut worst_peak = 0.0;
    for &(date, level) in levels {
        if level > peak.1 {
            peak = (date, level);
        }
        let percent = (1.0 - level / peak.1) * 100.0;
        // 浮点误差带来的极小回落不算。
        if percent > worst.map_or(1e-9, |drawdown| drawdown.percent) {
            worst = Some(Drawdown {
                percent,
                peak: peak.0,
                trough: date,
                recovered: None,
            });
            worst_peak = peak.1;
        }
    }
    let mut worst = worst?;
    worst.recovered = levels
        .iter()
        .find(|(date, level)| *date > worst.trough && *level >= worst_peak)
        .map(|(date, _)| *date);
    Some(worst)
}

/// 基准在这些日期上的累计涨跌（百分比），以第一个日期的收盘价为起点。
/// 某天没有收盘价就沿用前一个；第一个日期取不到价格时没有结果。
pub fn benchmark_returns(
    book: &PriceBook,
    symbol: &str,
    dates: &[NaiveDate],
) -> Option<Vec<(NaiveDate, Decimal)>> {
    let (first, rest) = dates.split_first()?;
    let base = book.close_on(symbol, *first)?.value;
    if base <= Decimal::ZERO {
        return None;
    }
    let mut close = base;
    let mut out = vec![(*first, Decimal::ZERO)];
    for date in rest {
        if let Some(price) = book.close_on(symbol, *date) {
            close = price.value;
        }
        out.push((*date, (close / base - Decimal::ONE) * Decimal::ONE_HUNDRED));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn series(points: &[(&str, i64)]) -> Vec<(NaiveDate, Decimal)> {
        points
            .iter()
            .map(|(date, percent)| (day(date), Decimal::from(*percent)))
            .collect()
    }

    #[test]
    fn short_ranges_are_not_annualized() {
        let stats = risk_stats(&series(&[("2026-01-01", 0), ("2026-02-01", 10)])).unwrap();
        assert!((stats.total_return - 10.0).abs() < 1e-9);
        assert_eq!(stats.annualized_return, None);
        assert_eq!(stats.volatility, None);
        assert_eq!(stats.sharpe, None);
        assert_eq!(stats.max_drawdown, None);
    }

    #[test]
    fn two_years_of_growth_annualize_to_the_yearly_rate() {
        // 两年涨 21%，年化约 10%。
        let stats = risk_stats(&series(&[("2024-01-01", 0), ("2026-01-01", 21)])).unwrap();
        let annual = stats.annualized_return.unwrap();
        assert!((annual - 10.0).abs() < 0.05, "{annual}");
    }

    #[test]
    fn the_deepest_fall_from_a_peak_is_the_max_drawdown() {
        let stats = risk_stats(&series(&[
            ("2026-01-01", 0),
            ("2026-02-01", 20),
            ("2026-03-01", -4),
            ("2026-04-01", 10),
            ("2026-05-01", 25),
        ]))
        .unwrap();
        let drawdown = stats.max_drawdown.unwrap();
        // 1.20 → 0.96，跌了 20%；5 月回到前高之上。
        assert!((drawdown.percent - 20.0).abs() < 1e-9);
        assert_eq!(drawdown.peak, day("2026-02-01"));
        assert_eq!(drawdown.trough, day("2026-03-01"));
        assert_eq!(drawdown.recovered, Some(day("2026-05-01")));
        assert!(stats.volatility.unwrap() > 0.0);
    }

    #[test]
    fn a_steady_rise_has_no_volatility_and_no_sharpe() {
        let stats = risk_stats(&series(&[
            ("2025-01-01", 0),
            ("2025-07-01", 0),
            ("2026-01-01", 0),
            ("2026-07-01", 0),
        ]))
        .unwrap();
        assert_eq!(stats.volatility, Some(0.0));
        assert_eq!(stats.sharpe, None);
        assert_eq!(stats.max_drawdown, None);
    }

    #[test]
    fn a_total_loss_has_no_statistics() {
        assert_eq!(
            risk_stats(&series(&[("2026-01-01", 0), ("2026-02-01", -100)])),
            None
        );
    }

    #[test]
    fn benchmark_returns_carry_the_last_close_over_gaps() {
        let mut book = PriceBook::new();
        let bar = |date: &str, close: i64| market::Bar {
            date: day(date),
            open: Decimal::from(close),
            high: Decimal::from(close),
            low: Decimal::from(close),
            close: Decimal::from(close),
        };
        book.insert(market::Series {
            symbol: "^GSPC".to_owned(),
            currency: "USD".to_owned(),
            bars: vec![bar("2026-01-02", 100), bar("2026-03-02", 110)],
            events: Vec::new(),
            quote: None,
        });
        let dates = [day("2026-01-03"), day("2026-03-02"), day("2026-05-01")];
        assert_eq!(
            benchmark_returns(&book, "^GSPC", &dates).unwrap(),
            vec![
                (dates[0], Decimal::ZERO),
                (dates[1], Decimal::from(10)),
                (dates[2], Decimal::from(10)),
            ]
        );
        assert_eq!(
            benchmark_returns(&book, "^GSPC", &[day("2025-01-01")]),
            None
        );
    }
}
