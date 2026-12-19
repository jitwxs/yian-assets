use ledger::Fiat;
use rust_decimal::Decimal;

/// 金额遮挡后的占位符。
pub const HIDDEN: &str = "••••••";

pub fn symbol(currency: Fiat) -> &'static str {
    match currency {
        Fiat::Cny => "¥",
        Fiat::Usd => "$",
        Fiat::Hkd => "HK$",
        Fiat::Sgd => "S$",
    }
}

/// 带货币符号、千分位和两位小数的金额，例如 `¥1,234.50`、`-$80.00`。
pub(super) fn currency_amount(amount: Decimal, currency: Fiat) -> String {
    let rounded = amount.round_dp(2);
    let negative = rounded.is_sign_negative() && !rounded.is_zero();
    let text = format!("{:.2}", rounded.abs());
    let sign = if negative { "-" } else { "" };
    format!("{sign}{}{}", symbol(currency), group_digits(&text))
}

/// 纵坐标的整齐刻度：间隔取 1、2、5 × 10ⁿ，上下限向外取整到间隔的倍数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NiceScale {
    pub low: f64,
    pub high: f64,
    pub step: f64,
}

impl NiceScale {
    /// 覆盖 `[min, max]`，最多约 `target` 个间隔。
    pub(crate) fn new(min: f64, max: f64, target: usize) -> Self {
        let (min, max) = if min.is_finite() && max.is_finite() {
            (min.min(max), min.max(max))
        } else {
            (0.0, 1.0)
        };
        let span = if max - min > f64::EPSILON * max.abs().max(1.0) {
            max - min
        } else {
            // 只有一个值时，上下各留出它的 1%（至少 1）。
            (min.abs() * 0.02).max(1.0)
        };
        let raw = span / target.max(1) as f64;
        let magnitude = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 2.5, 5.0, 10.0]
            .into_iter()
            .map(|factor| factor * magnitude)
            .find(|step| *step >= raw)
            .unwrap_or(10.0 * magnitude);
        let centre = (min + max) / 2.0;
        let (min, max) = if max - min > f64::EPSILON * max.abs().max(1.0) {
            (min, max)
        } else {
            (centre - span / 2.0, centre + span / 2.0)
        };
        let low = (min / step).floor() * step;
        let high = (max / step).ceil() * step;
        Self { low, high, step }
    }

    /// 刻度个数，含上下两端。
    pub(crate) fn count(&self) -> usize {
        (((self.high - self.low) / self.step).round() as usize + 1).max(2)
    }

    /// 刻度文字需要的小数位数，例如间隔 0.25 要两位，间隔 5 不要小数。
    pub(crate) fn decimals(&self) -> usize {
        (0..6)
            .find(|digits| {
                let scaled = self.step * 10f64.powi(*digits as i32);
                (scaled - scaled.round()).abs() < 1e-6 * scaled.abs().max(1.0)
            })
            .unwrap_or(6)
    }

    /// 从上到下的刻度值。
    pub(crate) fn ticks(&self) -> Vec<f64> {
        (0..self.count())
            .map(|index| self.high - self.step * index as f64)
            .collect()
    }

    /// 落在 `[low, high]` 内的整齐刻度（用于不能改纵向范围的 K 线图）。
    pub(crate) fn ticks_within(low: f64, high: f64, target: usize) -> (Vec<f64>, f64) {
        let scale = Self::new(low, high, target);
        let ticks = scale
            .ticks()
            .into_iter()
            .filter(|value| *value >= low - scale.step * 1e-9 && *value <= high + scale.step * 1e-9)
            .collect();
        (ticks, scale.step)
    }
}

pub(crate) fn integer_tick(value: f64) -> String {
    group_digits(&format!("{value:.0}"))
}

/// 坐标轴上的大数缩写：中文用「万 / 亿」，其他语言用 K / M / B。
pub(crate) fn compact_tick(value: f64) -> String {
    compact_number(value, rust_i18n::locale().starts_with("zh"))
}

fn compact_number(value: f64, chinese: bool) -> String {
    let magnitude = value.abs();
    let (scaled, unit) = if chinese {
        if magnitude >= 1e8 {
            (value / 1e8, "亿")
        } else if magnitude >= 1e4 {
            (value / 1e4, "万")
        } else {
            (value, "")
        }
    } else if magnitude >= 1e9 {
        (value / 1e9, "B")
    } else if magnitude >= 1e6 {
        (value / 1e6, "M")
    } else if magnitude >= 1e3 {
        (value / 1e3, "K")
    } else {
        (value, "")
    };
    let text = format!("{scaled:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{unit}")
}

/// 按三位一组格式化十进制字符串的整数部分，保留符号和小数。
pub(crate) fn group_digits(text: &str) -> String {
    let (sign, magnitude) = text
        .strip_prefix('-')
        .map_or(("", text), |rest| ("-", rest));
    let (whole, fraction) = magnitude.split_once('.').unwrap_or((magnitude, ""));
    let mut grouped = String::from(sign);
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if !fraction.is_empty() {
        grouped.push('.');
        grouped.push_str(fraction);
    }
    grouped
}

/// 两位小数的百分比。涨跌幅显示正负号。
pub(crate) fn percent(value: Decimal, signed: bool) -> String {
    let rounded = value.round_dp(2);
    if signed && !rounded.is_sign_negative() {
        format!("+{rounded:.2}%")
    } else {
        format!("{rounded:.2}%")
    }
}

/// 最大回撤，例如「-12.34%」。没有回落（或不到 0.005%）时是「0.00%」，不写成「-0.00%」。
pub(crate) fn drawdown(drawdown: Option<valuation::Drawdown>) -> String {
    match drawdown.map(|drawdown| drawdown.percent) {
        Some(percent) if percent >= 0.005 => format!("-{percent:.2}%"),
        _ => "0.00%".to_owned(),
    }
}

/// 涨和跌的颜色。默认红涨绿跌，之后由设置页的「涨跌颜色」决定。
pub fn rise_fall(cx: &gpui_kit::App) -> (gpui_kit::Hsla, gpui_kit::Hsla) {
    use gpui_kit::component::ActiveTheme as _;
    let theme = cx.theme();
    match crate::preferences::Preferences::global(cx)
        .read(cx)
        .rise_color()
    {
        crate::preferences::RiseColor::RedUp => (theme.danger, theme.success),
        crate::preferences::RiseColor::GreenUp => (theme.success, theme.danger),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_ticks_abbreviate_large_numbers_by_language() {
        assert_eq!(compact_number(1_200_000., true), "120万");
        assert_eq!(compact_number(250_000_000., true), "2.5亿");
        assert_eq!(compact_number(800., true), "800");
        assert_eq!(compact_number(1_200_000., false), "1.2M");
        assert_eq!(compact_number(-45_000., false), "-45K");
    }

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn no_drawdown_is_not_written_as_negative_zero() {
        let at = |percent: f64| {
            Some(valuation::Drawdown {
                percent,
                peak: chrono::NaiveDate::MIN,
                trough: chrono::NaiveDate::MIN,
                recovered: None,
            })
        };
        assert_eq!(drawdown(None), "0.00%");
        assert_eq!(drawdown(at(0.001)), "0.00%");
        assert_eq!(drawdown(at(12.345)), "-12.35%");
    }

    #[test]
    fn groups_thousands_and_pads_decimals() {
        assert_eq!(currency_amount(dec("1234.5"), Fiat::Cny), "¥1,234.50");
        assert_eq!(currency_amount(dec("1234567"), Fiat::Usd), "$1,234,567.00");
        assert_eq!(currency_amount(dec("999.999"), Fiat::Sgd), "S$1,000.00");
        assert_eq!(currency_amount(dec("0"), Fiat::Cny), "¥0.00");
    }

    #[test]
    fn negative_amounts_put_the_sign_first() {
        assert_eq!(currency_amount(dec("-80"), Fiat::Usd), "-$80.00");
        assert_eq!(currency_amount(dec("-0.001"), Fiat::Cny), "¥0.00");
    }
    #[test]
    fn nice_scales_use_round_steps_and_cover_the_data() {
        let scale = NiceScale::new(675_614.0, 930_819.0, 6);
        assert_eq!(scale.step, 50_000.0);
        assert_eq!((scale.low, scale.high), (650_000.0, 950_000.0));
        assert_eq!(scale.count(), 7);
        assert_eq!(scale.ticks()[..2], [950_000.0, 900_000.0]);

        let scale = NiceScale::new(330.5, 435.2, 6);
        assert_eq!(scale.step, 20.0);
        assert_eq!((scale.low, scale.high), (320.0, 440.0));

        let scale = NiceScale::new(0.9981, 0.9992, 6);
        assert!(scale.low <= 0.9981 && scale.high >= 0.9992);
        assert!((scale.step - 0.0002).abs() < 1e-12);

        assert_eq!(NiceScale::new(0.0, 2.8, 6).decimals(), 1);
        assert_eq!(NiceScale::new(0.0, 1.4, 6).decimals(), 2);
        assert_eq!(NiceScale::new(0.0, 30.0, 6).decimals(), 0);

        let flat = NiceScale::new(100.0, 100.0, 6);
        assert!(flat.low < 100.0 && flat.high > 100.0);

        let (ticks, step) = NiceScale::ticks_within(41_348.0, 51_846.0, 6);
        assert_eq!(step, 2_000.0);
        assert_eq!(
            ticks,
            vec![50_000.0, 48_000.0, 46_000.0, 44_000.0, 42_000.0]
        );
    }

    #[test]
    fn chart_ticks_use_full_grouped_integers() {
        assert_eq!(integer_tick(3_400_000.32), "3,400,000");
        assert_eq!(integer_tick(-12_480.8), "-12,481");
    }
}
