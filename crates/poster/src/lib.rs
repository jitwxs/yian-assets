//! 收益分享海报：把一段时间的净资产变化画成一张图（SVG，再栅格化成 PNG）。
//! 不依赖账本类型；金额是否显示由调用方决定（传 `None` 就不画金额）。

rust_i18n::i18n!("locales", fallback = "en");

use rust_i18n::t;
use std::fmt::Write as _;

pub const WIDTH: f64 = 1080.0;
pub const HEIGHT: f64 = 1350.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Poster {
    /// 例如「2026-01-01 至 2026-12-05」。
    pub period: String,
    /// 净资产序列，从旧到新。
    pub series: Vec<f64>,
    /// 同期黄金价格涨跌百分比。
    pub gold_percent: Option<f64>,
    /// 起止净资产的文字。隐私模式下为 `None`，海报上就不出现金额。
    pub amounts: Option<(String, String)>,
    /// 涨用的颜色和跌用的颜色（`#rrggbb`）。
    pub rise_color: String,
    pub fall_color: String,
}

/// 区间涨跌百分比。起点不为正时没有意义。
pub fn change_percent(series: &[f64]) -> Option<f64> {
    let (first, last) = (*series.first()?, *series.last()?);
    (series.len() >= 2 && first > 0.0).then(|| (last - first) / first * 100.0)
}

/// 最大回撤：从历史高点回落的最大百分比（正数）。
pub fn max_drawdown(series: &[f64]) -> f64 {
    let mut peak = f64::MIN;
    let mut worst = 0.0_f64;
    for value in series {
        peak = peak.max(*value);
        if peak > 0.0 {
            worst = worst.max((peak - value) / peak * 100.0);
        }
    }
    worst
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Poster {
    pub fn svg(&self) -> String {
        let change = change_percent(&self.series);
        let color = match change {
            Some(value) if value < 0.0 => &self.fall_color,
            _ => &self.rise_color,
        };
        let headline = change.map_or("—".to_owned(), |value| format!("{value:+.2}%"));
        let mut svg = String::new();
        let _ = write!(
            svg,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" font-family="PingFang SC, Microsoft YaHei, Noto Sans CJK SC, Noto Sans SC, sans-serif">
<rect width="{WIDTH}" height="{HEIGHT}" fill="#ffffff"/>
<text x="80" y="140" font-size="40" fill="#6b7280">{title}</text>
<text x="80" y="200" font-size="28" fill="#9ca3af">{period}</text>
<text x="80" y="400" font-size="150" font-weight="700" fill="{color}">{headline}</text>
"##,
            period = escape(&self.period),
            title = escape(&t!("poster.title")),
        );
        if let Some((start, end)) = &self.amounts {
            let _ = writeln!(
                svg,
                r##"<text x="80" y="480" font-size="36" fill="#374151">{} → {}</text>"##,
                escape(start),
                escape(end)
            );
        }
        svg.push_str(&self.chart(color));
        let mut y = 1040.0;
        let facts = [
            Some((
                t!("poster.max_drawdown"),
                format!("-{:.2}%", max_drawdown(&self.series)),
            )),
            self.gold_percent
                .map(|gold| (t!("poster.gold"), format!("{gold:+.2}%"))),
            self.gold_percent.zip(change).map(|(gold, mine)| {
                (
                    t!("poster.versus_gold"),
                    t!("poster.points", value = format!("{:+.2}", mine - gold)).into_owned(),
                )
            }),
        ];
        for (label, value) in facts.into_iter().flatten() {
            let label = escape(&label);
            let _ = writeln!(
                svg,
                r##"<text x="80" y="{y}" font-size="34" fill="#6b7280">{label}</text><text x="1000" y="{y}" font-size="34" text-anchor="end" fill="#111827">{value}</text>"##
            );
            y += 70.0;
        }
        let _ = write!(
            svg,
            r##"<text x="540" y="1300" font-size="24" text-anchor="middle" fill="#d1d5db">{}</text>
</svg>"##,
            escape(&t!("poster.footer"))
        );
        svg
    }

    fn chart(&self, color: &str) -> String {
        let (left, top, width, height) = (80.0, 560.0, 920.0, 400.0);
        if self.series.len() < 2 {
            return String::new();
        }
        let min = self.series.iter().copied().fold(f64::MAX, f64::min);
        let max = self.series.iter().copied().fold(f64::MIN, f64::max);
        let span = if (max - min).abs() < f64::EPSILON {
            1.0
        } else {
            max - min
        };
        let last = (self.series.len() - 1) as f64;
        let points: Vec<String> = self
            .series
            .iter()
            .enumerate()
            .map(|(index, value)| {
                format!(
                    "{:.1},{:.1}",
                    left + width * index as f64 / last,
                    top + height - (value - min) / span * height
                )
            })
            .collect();
        format!(
            r##"<polygon points="{left},{base} {line} {right},{base}" fill="{color}" fill-opacity="0.12"/>
<polyline points="{line}" fill="none" stroke="{color}" stroke-width="5" stroke-linejoin="round"/>
"##,
            base = top + height,
            right = left + width,
            line = points.join(" "),
        )
    }

    /// 渲染成 PNG。字体取系统里装的；找不到中文字体时文字可能显示成空白。
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut options = resvg::usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        let tree = resvg::usvg::Tree::from_str(&self.svg(), &options).map_err(|e| e.to_string())?;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(WIDTH as u32, HEIGHT as u32)
            .ok_or_else(|| t!("poster.canvas_failed").into_owned())?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap.encode_png().map_err(|e| e.to_string())
    }
}
