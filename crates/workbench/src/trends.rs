use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    chart::{AreaChart, CandlestickChart, LineChart},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    progress::Progress,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, relative,
};
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use rust_i18n::t;
use valuation::{AllocationDimension, Period};

use crate::format;
use crate::overview::TrendRange;
use crate::shell::Shell;
use crate::ui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrendsTab {
    #[default]
    Trend,
    Allocation,
    Review,
}

impl TrendsTab {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Trend, "analysis-trend"),
        (Self::Allocation, "analysis-allocation"),
        (Self::Review, "analysis-review"),
    ];

    fn label(self) -> SharedString {
        match self {
            Self::Trend => t!("analysis.tab.trend"),
            Self::Allocation => t!("analysis.tab.allocation"),
            Self::Review => t!("analysis.tab.review"),
        }
        .into()
    }
}

/// 配置页的两种看法：明细、版图（面积看规模，可点进下一级）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AllocationView {
    #[default]
    Overview,
    Map,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartKind {
    #[default]
    Area,
    Candles,
}

pub(crate) struct TrendsState {
    pub tab: TrendsTab,
    pub range: TrendRange,
    pub chart: ChartKind,
    return_view: bool,
    pub dimension: AllocationDimension,
    pub allocation_view: AllocationView,
    /// 版图点进去的分组。
    pub map_focus: Option<String>,
    pub volatility: bool,
    pub period: Period,
    pub calendar: crate::profit_calendar::CalendarState,
}

impl Default for TrendsState {
    fn default() -> Self {
        Self {
            tab: TrendsTab::default(),
            range: TrendRange::default(),
            chart: ChartKind::default(),
            return_view: false,
            dimension: AllocationDimension::Class,
            allocation_view: AllocationView::Overview,
            map_focus: None,
            volatility: false,
            period: Period::Year,
            calendar: Default::default(),
        }
    }
}

/// 每根 K 线最多对应多少期，超过就合并。
const MAX_CANDLES: usize = 48;

impl Shell {
    pub fn show_trends_tab(&mut self, tab: TrendsTab, cx: &mut Context<Self>) {
        self.show(crate::navigation::Destination::Analysis, cx);
        self.trends.tab = tab;
        cx.notify();
    }

    pub(crate) fn trends_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        if ledger.snapshots().is_empty() {
            return crate::pages::placeholder(t!("overview.no_records"), cx);
        }
        let tab = self.trends.tab;
        let tabs = ui::segmented("analysis-tabs")
            .children(TrendsTab::ALL.map(|(option, id)| {
                let label = option.label();
                ui::Toggle::new(id)
                    .label(label.clone())
                    .tooltip(label)
                    .checked(option == tab)
            }))
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                if let Some(index) = checked.iter().position(|on| *on) {
                    this.trends.tab = TrendsTab::ALL[index].0;
                    cx.notify();
                }
            }));
        let body = match tab {
            TrendsTab::Trend => self.net_worth_tab(cx),
            TrendsTab::Allocation => self.allocation_tab(cx),
            TrendsTab::Review => self.review_tab(cx),
        };
        v_flex()
            .id("analysis")
            .test_support()
            .size_full()
            .p_6()
            .gap_4()
            .child(
                h_flex()
                    .justify_between()
                    .child(tabs)
                    .child(self.analysis_menu(cx)),
            )
            .child(
                div()
                    .id("trends-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn analysis_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.weak_entity();
        Button::new("analysis-menu")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .accessibility_label(t!("analysis.actions"))
            .dropdown_menu(move |menu, _, _| {
                let shell = shell.clone();
                menu.item(PopupMenuItem::new(t!("analysis.export_poster")).on_click(
                    move |_, window, cx| {
                        shell
                            .update(cx, |this, cx| this.export_poster(window, cx))
                            .ok();
                    },
                ))
            })
    }

    fn net_worth_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let book = self.market.read(cx).book();
        let (rise, fall) = format::rise_fall(cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        let history = crate::valuations::history(cx);
        let points = &history.points;
        let range = self.trends.range;
        let shown = range.select(points);
        let kind = self.trends.chart;
        let interval = shown
            .first()
            .zip(shown.last())
            .map(|(start, end)| valuation::change(start.net_worth, end.net_worth));
        let chart_color = interval.map_or(muted, |(delta, _)| {
            if delta > Decimal::ZERO {
                rise
            } else if delta < Decimal::ZERO {
                fall
            } else {
                muted
            }
        });
        let returns = self.trends.return_view;
        let hero = shown.first().zip(shown.last()).map(|(start, end)| {
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::caption(format!("{} → {}", start.date, end.date), cx))
                .child(ui::number(ui::money(start.net_worth, currency, hidden)))
                .child(ui::caption("→", cx))
                .child(ui::number(ui::money(end.net_worth, currency, hidden)))
                .when_some(
                    interval.filter(|_| shown.len() > 1),
                    |row, (amount, percent)| {
                        row.child(ui::change(amount, percent, currency, hidden, cx))
                    },
                )
        });

        let controls = h_flex()
            .justify_between()
            .items_center()
            .child(
                ui::segmented("trends-range")
                    .children(TrendRange::ALL.map(|option| {
                        ui::Toggle::new(option.label())
                            .label(option.label())
                            .checked(option == range)
                    }))
                    .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            this.trends.range = TrendRange::ALL[index];
                            cx.notify();
                        }
                    })),
            )
            .child(
                ui::range_chips(
                    "trends-metric",
                    [
                        ui::Toggle::new("trends-amount")
                            .label(t!("analysis.chart.amount"))
                            .checked(!returns),
                        ui::Toggle::new("trends-return")
                            .label(t!("analysis.chart.return"))
                            .checked(returns),
                    ],
                )
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.trends.return_view = index == 1;
                        cx.notify();
                    }
                })),
            )
            .when(!returns, |row| {
                row.child(
                    ui::segmented("trends-chart")
                        .children([
                            ui::Toggle::new("chart-area")
                                .label(t!("analysis.chart.line"))
                                .checked(kind == ChartKind::Area),
                            ui::Toggle::new("chart-candles")
                                .label("K")
                                .checked(kind == ChartKind::Candles),
                        ])
                        .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                            if let Some(index) = checked.iter().position(|on| *on) {
                                this.trends.chart = if index == 0 {
                                    ChartKind::Area
                                } else {
                                    ChartKind::Candles
                                };
                                cx.notify();
                            }
                        })),
                )
            });

        let to_f64 = |value: Decimal| value.to_f64().unwrap_or_default();
        let worths: Vec<f64> = shown.iter().map(|point| to_f64(point.net_worth)).collect();
        let (worth_min, worth_max) = worths
            .iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        let worth_scale = format::NiceScale::new(worth_min, worth_max, 5);
        // 时间加权收益率，以及同期基准的涨跌（按相同日期取收盘价）。
        let growth = shown.first().map_or_else(Vec::new, |point| {
            valuation::time_weighted_returns(ledger, book, currency, point.date)
        });
        let benchmark = preferences.benchmark().map(str::to_owned);
        let dates: Vec<chrono::NaiveDate> = growth.iter().map(|(date, _)| *date).collect();
        let bench = benchmark
            .as_deref()
            .filter(|_| dates.len() >= 2)
            .and_then(|symbol| valuation::benchmark_returns(book, symbol, &dates));
        let risk = self.risk_card(&growth, bench.as_deref(), benchmark.as_deref(), cx);
        let legend = returns.then(|| self.return_legend(&growth, bench.as_deref(), cx));
        let chart: AnyElement = if returns {
            if growth.len() < 2 {
                ui::caption(t!("analysis.return.too_few"), cx).into_any_element()
            } else {
                let color = growth
                    .last()
                    .map_or(muted, |(_, percent)| ui::change_color(*percent, cx));
                let compare = cx.theme().muted_foreground.opacity(0.9);
                let data: Vec<(chrono::NaiveDate, Decimal, Option<Decimal>)> = growth
                    .iter()
                    .enumerate()
                    .map(|(index, (date, percent))| {
                        let other = bench
                            .as_ref()
                            .and_then(|series| series.get(index))
                            .map(|(_, value)| *value);
                        (*date, *percent, other)
                    })
                    .collect();
                let (min, max) = data
                    .iter()
                    .flat_map(|(_, mine, other)| [Some(*mine), *other])
                    .flatten()
                    .map(to_f64)
                    .fold((0.0_f64, 0.0_f64), |(lo, hi), value| {
                        (lo.min(value), hi.max(value))
                    });
                let pct_scale = format::NiceScale::new(min, max, 5);
                let tick = move |value: f64| {
                    let decimals = pct_scale.decimals();
                    format!("{value:.decimals$}%")
                };
                let bench_line = bench.as_ref().map(|_| {
                    div().absolute().top_0().left_0().size_full().child(
                        LineChart::new(data.clone())
                            .id("trends-benchmark-line")
                            .x(|(date, _, _)| SharedString::from(date.to_string()))
                            .y(|(_, _, other)| other.and_then(|v| v.to_f64()).unwrap_or_default())
                            .stroke(compare)
                            .linear()
                            .grid(false)
                            .y_axis(false)
                            .y_domain(pct_scale.low, pct_scale.high)
                            .y_tick_count(pct_scale.count())
                            .tick_margin(2)
                            .interactive(false)
                            .appear_key((range.label(), benchmark.clone()))
                            .accessibility_label(t!("analysis.benchmark.chart")),
                    )
                });
                let axis = crate::quotes::value_axis(
                    pct_scale.low,
                    pct_scale.high,
                    260.,
                    &pct_scale.ticks(),
                    pct_scale.step,
                    move |value, _| tick(value),
                )
                .text_color(muted);
                h_flex()
                    .id("trends-return-chart")
                    .test_support()
                    .h(px(260.))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .h_full()
                            .children(bench_line)
                            .child(
                                div().absolute().top_0().left_0().size_full().child(
                                    AreaChart::new(data)
                                        .id("trends-return-area")
                                        .x(|(date, _, _)| SharedString::from(date.to_string()))
                                        .y(|(_, pct, _)| pct.to_f64().unwrap_or_default())
                                        .stroke(color)
                                        .fill(ui::area_fill(color))
                                        .linear()
                                        .y_axis(false)
                                        .y_domain(pct_scale.low, pct_scale.high)
                                        .y_tick_count(pct_scale.count())
                                        .reference_line(0.)
                                        .tooltip_value(|(_, pct, other), _, _| {
                                            match other {
                                                Some(other) => t!(
                                                    "analysis.return.tooltip",
                                                    mine = format::percent(*pct, true),
                                                    benchmark = format::percent(*other, true)
                                                )
                                                .to_string(),
                                                None => format::percent(*pct, true),
                                            }
                                            .into()
                                        })
                                        .tick_margin(2)
                                        .appear_key(range.label())
                                        .accessibility_label(t!("analysis.return.chart")),
                                ),
                            ),
                    )
                    .child(axis)
                    .into_any_element()
            }
        } else if shown.len() < 2 {
            div()
                .text_sm()
                .text_color(muted)
                .child(t!("analysis.too_few"))
                .into_any_element()
        } else if kind == ChartKind::Area {
            let axis = if hidden {
                div().w(px(64.)).flex_shrink_0()
            } else {
                crate::quotes::value_axis(
                    worth_scale.low,
                    worth_scale.high,
                    260.,
                    &worth_scale.ticks(),
                    worth_scale.step,
                    |value, _| format::compact_tick(value),
                )
                .text_color(muted)
            };
            h_flex()
                .id("trends-area")
                .test_support()
                .h(px(260.))
                .items_start()
                .child(
                    div().flex_1().min_w_0().h_full().child(
                        AreaChart::new(shown.clone())
                            .id("trends-area-chart")
                            .x(|point| SharedString::from(point.date.format("%Y-%m").to_string()))
                            .y(move |point| to_f64(point.net_worth))
                            .stroke(chart_color)
                            .fill(ui::area_fill(chart_color))
                            .linear()
                            .y_axis(false)
                            .y_domain(worth_scale.low, worth_scale.high)
                            .y_tick_count(worth_scale.count())
                            .tick_margin(2)
                            .interactive(!hidden)
                            .appear_key(range.label())
                            .tooltip_value(move |_, _, value| {
                                ui::money(
                                    Decimal::try_from(value).unwrap_or_default(),
                                    currency,
                                    false,
                                )
                                .into()
                            })
                            .accessibility_label(t!("analysis.net_worth.chart")),
                    ),
                )
                .child(axis)
                .into_any_element()
        } else {
            let candles = valuation::snapshot_candles(&shown, MAX_CANDLES);
            let lows = candles
                .iter()
                .map(|c| to_f64(c.low))
                .fold(f64::MAX, f64::min);
            let highs = candles
                .iter()
                .map(|c| to_f64(c.high))
                .fold(f64::MIN, f64::max);
            let (ticks, step) = format::NiceScale::ticks_within(lows, highs, 5);
            let axis = crate::quotes::value_axis(lows, highs, 260.0, &ticks, step, |value, _| {
                format::compact_tick(value)
            });
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .id("trends-candles")
                        .test_support()
                        .h(px(260.))
                        .child(
                            div().flex_1().min_w_0().h_full().child(
                                CandlestickChart::new(candles)
                                    .id("trends-candle-chart")
                                    .x(|candle| {
                                        SharedString::from(candle.date.format("%Y-%m").to_string())
                                    })
                                    .open(move |candle| to_f64(candle.open))
                                    .high(move |candle| to_f64(candle.high))
                                    .low(move |candle| to_f64(candle.low))
                                    .close(move |candle| to_f64(candle.close))
                                    .bullish(rise)
                                    .bearish(fall)
                                    .grid(false)
                                    .interactive(!hidden)
                                    .appear_key(range.label())
                                    .accessibility_label(t!("analysis.candles.chart")),
                            ),
                        )
                        .child(if hidden {
                            div().w(px(64.)).flex_shrink_0()
                        } else {
                            axis.text_color(muted)
                        }),
                )
                .child(ui::info_tip(
                    "record-candle-info",
                    t!("analysis.candles.info"),
                ))
                .into_any_element()
        };

        // 增减拆解：范围内所有相邻两期之和。
        let breakdown = shown
            .first()
            .filter(|_| shown.len() >= 2)
            .map(|first| valuation::breakdown_since(ledger, book, currency, first.date));
        let breakdown_view =
            breakdown
                .zip(shown.first().zip(shown.last()))
                .map(|(parts, (first, last))| {
                    waterfall(first.net_worth, last.net_worth, parts, currency, hidden, cx)
                });

        v_flex()
            .gap_4()
            .child(controls)
            .children(hero)
            .child(chart)
            .children(legend)
            .children(risk)
            .children(breakdown_view)
            .child(self.profit_calendar(cx))
            .into_any_element()
    }

    /// 收益率图下方：组合、基准和超额收益，以及选基准的菜单。
    fn return_legend(
        &self,
        growth: &[(chrono::NaiveDate, Decimal)],
        bench: Option<&[(chrono::NaiveDate, Decimal)]>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let preferences = self.preferences.read(cx);
        let symbol = preferences.benchmark().map(str::to_owned);
        let name = symbol
            .as_deref()
            .map(|symbol| benchmark_name(symbol, preferences.followed_quotes()));
        let mine = growth.last().map(|(_, percent)| *percent);
        let other = bench
            .and_then(|series| series.last())
            .map(|(_, percent)| *percent);
        let swatch = |color: gpui_kit::Hsla| div().w(px(12.)).h(px(3.)).rounded_sm().bg(color);
        let mine_color = mine.map_or(cx.theme().muted_foreground, |p| ui::change_color(p, cx));
        let compare = cx.theme().muted_foreground.opacity(0.9);
        let status = match (&name, other) {
            (Some(_), Some(_)) | (None, _) => None,
            (Some(name), None) if self.market.read(cx).is_refreshing() => {
                Some(t!("analysis.benchmark.loading", name = name).to_string())
            }
            (Some(name), None) => Some(t!("analysis.benchmark.no_data", name = name).to_string()),
        };
        h_flex()
            .id("trends-legend")
            .test_support()
            .gap_4()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(swatch(mine_color))
                            .child(ui::caption(t!("analysis.portfolio"), cx))
                            .children(mine.map(|p| ui::change_percent(p, cx))),
                    )
                    .when_some(name.clone().zip(other), |row, (name, other)| {
                        let excess = mine.map(|mine| mine - other);
                        row.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(swatch(compare))
                                .child(ui::caption(name, cx))
                                .child(ui::change_percent(other, cx)),
                        )
                        .when_some(excess, |row, excess| {
                            row.child(
                                h_flex()
                                    .id("trends-excess")
                                    .test_support()
                                    .gap_2()
                                    .items_center()
                                    .child(ui::caption(t!("analysis.excess"), cx))
                                    .child(
                                        ui::number(t!(
                                            "analysis.excess.points",
                                            points = signed(excess.round_dp(2))
                                        ))
                                        .text_color(ui::change_color(excess, cx)),
                                    ),
                            )
                        })
                    })
                    .children(status.map(|text| ui::caption(text, cx))),
            )
            .child(self.benchmark_menu(name, cx))
            .into_any_element()
    }

    fn benchmark_menu(&self, name: Option<String>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let preferences = self.preferences.read(cx);
        let current = preferences.benchmark().map(str::to_owned);
        let mut options: Vec<(Option<String>, String)> =
            vec![(None, t!("analysis.benchmark.none").to_string())];
        options.extend(
            BENCHMARKS
                .iter()
                .map(|(symbol, key)| (Some((*symbol).to_owned()), t!(*key).into_owned())),
        );
        options.extend(
            preferences
                .followed_quotes()
                .iter()
                .filter(|quote| !BENCHMARKS.iter().any(|(symbol, _)| *symbol == quote.symbol))
                .map(|quote| (Some(quote.symbol.clone()), quote.name.clone())),
        );
        let shell = cx.weak_entity();
        Button::new("trends-benchmark")
            .ghost()
            .small()
            .label(name.map_or_else(
                || t!("analysis.benchmark"),
                |name| t!("analysis.benchmark.selected", name = name),
            ))
            .icon(IconName::ChevronDown)
            .dropdown_menu(move |menu, _, _| {
                options.iter().fold(menu, |menu, (symbol, label)| {
                    let shell = shell.clone();
                    let picked = symbol.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(*symbol == current)
                            .on_click(move |_, _, cx| {
                                let picked = picked.clone();
                                shell
                                    .update(cx, |this, cx| {
                                        this.preferences.update(cx, |preferences, cx| {
                                            preferences.set_benchmark(picked, cx)
                                        });
                                        this.refresh_market(false, cx);
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    )
                })
            })
    }

    /// 收益与风险：组合（时间加权）和基准在同一组日期上的统计。
    fn risk_card(
        &self,
        growth: &[(chrono::NaiveDate, Decimal)],
        bench: Option<&[(chrono::NaiveDate, Decimal)]>,
        benchmark: Option<&str>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let mine = valuation::risk_stats(growth)?;
        let preferences = self.preferences.read(cx);
        let other = bench
            .and_then(valuation::risk_stats)
            .zip(benchmark.map(|symbol| benchmark_name(symbol, preferences.followed_quotes())));
        let muted = cx.theme().muted_foreground;
        let colored = |value: Option<f64>, text: String| {
            let color = value
                .and_then(|value| Decimal::try_from(value).ok())
                .map_or(muted, |value| ui::change_color(value, cx));
            ui::number(text).text_color(color)
        };
        type Metric = fn(&valuation::RiskStats) -> (Option<f64>, String, bool);
        let metrics: [(&'static str, SharedString, Metric); 5] = [
            ("risk-total", t!("risk.total").into(), |stats| {
                (
                    Some(stats.total_return),
                    format!("{}%", signed_f64(stats.total_return)),
                    true,
                )
            }),
            (
                "risk-annual",
                t!("risk.annual").into(),
                |stats| match stats.annualized_return {
                    Some(value) => (Some(value), format!("{}%", signed_f64(value)), true),
                    None => (None, "—".to_owned(), false),
                },
            ),
            ("risk-volatility", t!("risk.volatility").into(), |stats| {
                (
                    None,
                    stats
                        .volatility
                        .map_or("—".to_owned(), |v| format!("{v:.2}%")),
                    false,
                )
            }),
            ("risk-drawdown", t!("risk.drawdown").into(), |stats| {
                (None, format::drawdown(stats.max_drawdown), false)
            }),
            ("risk-sharpe", t!("risk.sharpe").into(), |stats| {
                (
                    None,
                    stats.sharpe.map_or("—".to_owned(), |v| format!("{v:.2}")),
                    false,
                )
            }),
        ];
        let cell = |stats: &valuation::RiskStats, metric: Metric| {
            let (value, text, tinted) = metric(stats);
            if tinted {
                colored(value, text)
            } else {
                ui::number(text)
            }
            .flex_1()
            .text_right()
        };
        let header = h_flex()
            .gap_3()
            .child(div().w_24())
            .child(
                ui::caption(t!("analysis.portfolio"), cx)
                    .flex_1()
                    .text_right(),
            )
            .when_some(other.as_ref(), |row, (_, name)| {
                row.child(ui::caption(name.clone(), cx).flex_1().text_right())
            });
        let rows = metrics.map(|(id, label, metric)| {
            h_flex()
                .id(id)
                .test_support()
                .gap_3()
                .py_1()
                .child(ui::caption(label, cx).w_24())
                .child(cell(&mine, metric))
                .when_some(other.as_ref(), |row, (stats, _)| {
                    row.child(cell(stats, metric))
                })
        });
        let drawdown = mine.max_drawdown.map(|drawdown| {
            let recovered = drawdown.recovered.map_or(t!("risk.not_recovered"), |date| {
                t!("risk.recovered", date = date)
            });
            ui::caption(
                t!(
                    "risk.drawdown.detail",
                    peak = drawdown.peak,
                    trough = drawdown.trough,
                    recovered = recovered
                ),
                cx,
            )
        });
        Some(
            ui::card(cx)
                .id("risk-stats")
                .test_support()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .child(ui::caption(t!("risk.title"), cx))
                        .child(ui::info_tip("risk-info", t!("risk.info"))),
                )
                .child(header)
                .children(rows)
                .children(drawdown)
                .into_any_element(),
        )
    }

    fn review_tab(&self, cx: &Context<Self>) -> AnyElement {
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let history = crate::valuations::history(cx);
        let points = &history.points;
        let period = self.trends.period;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let (rise, fall) = format::rise_fall(cx);
        let column = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .font_features(ui::tabular_numbers())
                .child(text)
        };
        let row = || {
            h_flex()
                .py_2()
                .gap_3()
                .text_sm()
                .border_b_1()
                .border_color(border)
        };
        let figure = |value| ui::money(value, currency, hidden);
        let volatility = self.trends.volatility;
        let mut rows = valuation::review(points, period);
        if volatility {
            rows.sort_by(|a, b| b.percent.map(|v| v.abs()).cmp(&a.percent.map(|v| v.abs())));
        }
        let table = v_flex()
            .id("review")
            .test_support()
            .child(
                row()
                    .text_color(muted)
                    .child(div().w_24().child(t!("review.period")))
                    .child(column(t!("review.start").into_owned()))
                    .child(column(t!("review.end").into_owned()))
                    .child(column(t!("review.change").into_owned()))
                    .child(column(t!("review.change_rate").into_owned()))
                    .child(ui::caption(t!("review.trend"), cx).w(px(72.)).text_center()),
            )
            .children(rows.into_iter().map(|value| {
                let color = if value.change > Decimal::ZERO {
                    rise
                } else if value.change < Decimal::ZERO {
                    fall
                } else {
                    muted
                };
                row()
                    .child(div().w_24().child(value.label.clone()))
                    .child(column(figure(value.start)))
                    .child(column(figure(value.end)))
                    .child(
                        column(if hidden {
                            format::HIDDEN.to_owned()
                        } else if value.change > Decimal::ZERO {
                            format!("+{}", figure(value.change))
                        } else {
                            figure(value.change)
                        })
                        .text_color(color),
                    )
                    .child(
                        column(
                            value
                                .percent
                                .map_or("—".to_owned(), |p| format::percent(p, true)),
                        )
                        .text_color(color),
                    )
                    .child(ui::sparkline(
                        format!("review-sparkline-{}", value.label),
                        &value.points,
                        cx,
                    ))
            }));
        let milestone = points.last().filter(|_| !hidden).map(|point| {
            let steps = valuation::milestones(point.net_worth);
            v_flex()
                .id("milestones")
                .test_support()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("review.milestones")),
                )
                .child(
                    h_flex()
                        .gap_4()
                        .flex_wrap()
                        .children(steps.achieved.iter().map(|step| {
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .child(div().size_2().rounded_full().bg(cx.theme().foreground))
                                .child(figure(*step))
                        }))
                        .child(
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .text_color(muted)
                                .child(div().size_2().rounded_full().border_1().border_color(muted))
                                .child(figure(steps.next))
                                .child(format::percent(steps.progress, false)),
                        ),
                )
                .child(
                    Progress::new("milestone-progress")
                        .value(steps.progress.to_f32().unwrap_or_default()),
                )
        });
        v_flex()
            .gap_4()
            .children(milestone)
            .child(
                h_flex()
                    .gap_3()
                    .justify_between()
                    .child(
                        ui::segmented("review-period")
                            .children([
                                ui::Toggle::new("review-year")
                                    .label(t!("review.by_year"))
                                    .checked(period == Period::Year),
                                ui::Toggle::new("review-month")
                                    .label(t!("review.by_month"))
                                    .checked(period == Period::Month),
                            ])
                            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                                if let Some(index) = checked.iter().position(|on| *on) {
                                    this.trends.period = [Period::Year, Period::Month][index];
                                    this.trends.volatility = false;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        ui::segmented("review-sort")
                            .children([
                                ui::Toggle::new("review-sort-time")
                                    .label(t!("review.by_time"))
                                    .checked(!volatility),
                                ui::Toggle::new("review-sort-volatility")
                                    .label(t!("review.by_change"))
                                    .checked(volatility),
                            ])
                            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                                if let Some(index) = checked.iter().position(|on| *on) {
                                    this.trends.volatility = index == 1;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(table)
            .into_any_element()
    }
}

/// 走势页可选的对比基准：常见指数。关注的行情也可以选。
/// （代码，名称的翻译键）。
const BENCHMARKS: [(&str, &str); 5] = [
    ("^GSPC", "benchmark.sp500"),
    ("^NDX", "benchmark.nasdaq100"),
    ("000300.SS", "benchmark.csi300"),
    ("^HSI", "benchmark.hang_seng"),
    ("GC=F", "benchmark.gold_futures"),
];

pub(crate) fn benchmark_name(
    symbol: &str,
    followed: &[crate::preferences::FollowedQuote],
) -> String {
    BENCHMARKS
        .iter()
        .find(|(code, _)| *code == symbol)
        .map(|(_, key)| t!(*key).into_owned())
        .or_else(|| {
            followed
                .iter()
                .find(|quote| quote.symbol == symbol)
                .map(|quote| quote.name.clone())
        })
        .unwrap_or_else(|| symbol.to_owned())
}

fn signed(value: Decimal) -> String {
    if value.is_sign_negative() {
        format!("{value:.2}")
    } else {
        format!("+{value:.2}")
    }
}

fn signed_f64(value: f64) -> String {
    if value < 0.0 {
        format!("{value:.2}")
    } else {
        format!("+{value:.2}")
    }
}

fn waterfall(
    start: Decimal,
    end: Decimal,
    parts: valuation::Breakdown,
    currency: ledger::Fiat,
    hidden: bool,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let after_add = start + parts.increase;
    let after_remove = after_add - parts.decrease;
    let steps = [
        (t!("review.start"), Decimal::ZERO, start, false),
        (t!("breakdown.increase"), start, after_add, true),
        (t!("breakdown.decrease"), after_add, after_remove, true),
        (t!("breakdown.revaluation"), after_remove, end, true),
        (t!("review.end"), Decimal::ZERO, end, false),
    ];
    let (min, max) = steps.iter().fold(
        (Decimal::ZERO, Decimal::ZERO),
        |(min, max), (_, from, to, _)| (min.min(*from).min(*to), max.max(*from).max(*to)),
    );
    let scale = (max - min).max(Decimal::ONE);
    let position = |value: Decimal| ((value - min) / scale).to_f32().unwrap_or_default();
    ui::card(cx)
        .id("breakdown")
        .test_support()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .child(ui::caption(t!("breakdown.title"), cx))
                .child(ui::info_tip("breakdown-info", t!("breakdown.info"))),
        )
        .children(steps.map(|(label, from, to, change)| {
            let delta = to - from;
            let color = if change {
                ui::change_color(delta, cx)
            } else {
                cx.theme().muted_foreground
            };
            let left = position(from.min(to));
            let width = position(from.max(to)) - left;
            h_flex()
                .gap_3()
                .child(ui::caption(label, cx).w_20().flex_shrink_0())
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .h_3()
                        .bg(cx.theme().background)
                        .rounded_sm()
                        .child(
                            div()
                                .absolute()
                                .left(relative(left))
                                .h_full()
                                .w(relative(width))
                                .bg(color)
                                .rounded_sm(),
                        ),
                )
                .child(div().w(px(145.)).flex_shrink_0().child(if change {
                    ui::change(delta, None, currency, hidden, cx)
                } else {
                    ui::amount(to, currency, hidden)
                }))
        }))
}
