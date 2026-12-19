use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    chart::{AreaChart, PieChart},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    popover::Popover,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px,
};
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use rust_i18n::t;

use crate::ui;
use crate::{Destination, preferences::DisplayCurrency, shell::Shell};

/// 距上一期记录多少天后提醒记录新的一期。
const STALE_DAYS: i64 = 35;
/// 首页走势图的高度，和顶部留给最高点的空白。
const CHART_HEIGHT: f32 = 188.;
const CHART_TOP: f32 = 10.;
/// 多少天没导出备份就提醒。
const BACKUP_REMINDER_DAYS: i64 = 30;

/// 趋势图的时间范围。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrendRange {
    Month,
    Quarter,
    HalfYear,
    /// 今年以来：从上一年最后一期起算。
    YearToDate,
    Year,
    #[default]
    All,
}

impl TrendRange {
    pub const ALL: [TrendRange; 6] = [
        Self::Month,
        Self::Quarter,
        Self::HalfYear,
        Self::YearToDate,
        Self::Year,
        Self::All,
    ];

    pub fn label(self) -> SharedString {
        match self {
            Self::Month => t!("range.month"),
            Self::Quarter => t!("range.quarter"),
            Self::HalfYear => t!("range.half_year"),
            Self::YearToDate => t!("range.ytd"),
            Self::Year => t!("range.year"),
            Self::All => t!("range.all"),
        }
        .into()
    }

    /// 稳定标识，用作元素 id。
    fn key(self) -> &'static str {
        match self {
            Self::Month => "1m",
            Self::Quarter => "3m",
            Self::HalfYear => "6m",
            Self::YearToDate => "ytd",
            Self::Year => "1y",
            Self::All => "all",
        }
    }

    fn days(self) -> Option<i64> {
        match self {
            Self::Month => Some(31),
            Self::Quarter => Some(92),
            Self::HalfYear => Some(183),
            Self::Year => Some(366),
            Self::YearToDate | Self::All => None,
        }
    }

    /// 只保留落在范围内的点，范围以最新一期为终点。
    pub fn select(self, points: &[valuation::Point]) -> Vec<valuation::Point> {
        let Some(last) = points.last() else {
            return Vec::new();
        };
        if self == Self::YearToDate {
            use chrono::Datelike as _;
            // 今年的各期，前面加上去年最后一期作起点，涨跌才是「今年以来」。
            let start = points
                .iter()
                .rposition(|point| point.date.year() < last.date.year())
                .unwrap_or(0);
            return points[start..].to_vec();
        }
        match self.days() {
            None => points.to_vec(),
            Some(days) => points
                .iter()
                .filter(|point| (last.date - point.date).num_days() <= days)
                .copied()
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttentionKind {
    Record(chrono::NaiveDate),
    Backup(Option<chrono::NaiveDate>),
    Quotes,
}

fn pending_attention<T>(
    items: impl IntoIterator<Item = (AttentionKind, T)>,
    dismissed: &[AttentionKind],
) -> impl Iterator<Item = (AttentionKind, T)> {
    items
        .into_iter()
        .filter(|(kind, _)| !dismissed.contains(kind))
}

impl Shell {
    pub(crate) fn overview_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let book = self.market.read(cx).book();
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        let Some(latest) = ledger.latest() else {
            return crate::pages::placeholder(t!("overview.no_records"), cx);
        };
        let history = crate::valuations::history(cx);
        let points = &history.points;
        let on_date = history
            .valuations
            .last()
            .expect("the latest snapshot has a valuation");
        let live = valuation::value_snapshot(latest, book, currency, valuation::Basis::Latest);
        let show = |amount| ui::money(amount, currency, hidden);

        let change = points
            .len()
            .checked_sub(2)
            .map(|index| valuation::change(points[index].net_worth, on_date.net_worth()));

        let shown = self.range.select(points);
        let range = self.range;

        let today = chrono::Local::now().date_naive();
        let mut attention = Vec::new();
        if (today - latest.date()).num_days() > STALE_DAYS && !self.is_editing() {
            attention.push((
                AttentionKind::Record(latest.date()),
                (
                    "attention-new-snapshot",
                    t!("overview.attention.record").to_string(),
                    t!("palette.new_snapshot"),
                ),
            ));
        }
        let model = self.ledger.read(cx);
        if preferences.backup_reminder() && model.source() == crate::ledger_model::DataSource::Saved
        {
            let text = match model.last_backup().map(|date| (today - date).num_days()) {
                None => Some(t!("overview.attention.backup_never").to_string()),
                Some(days) if days >= BACKUP_REMINDER_DAYS => {
                    Some(t!("overview.attention.backup_days", days = days).to_string())
                }
                _ => None,
            };
            if let Some(text) = text {
                attention.push((
                    AttentionKind::Backup(model.last_backup()),
                    ("attention-backup", text, t!("palette.export_backup")),
                ));
            }
        }
        if on_date.missing() > 0 {
            attention.push((
                AttentionKind::Quotes,
                (
                    "attention-refresh",
                    t!("overview.attention.missing", count = on_date.missing()).to_string(),
                    t!("palette.refresh_market"),
                ),
            ));
        }

        let attention: Vec<_> = pending_attention(attention, &self.dismissed_attention).collect();
        let use_record = live.missing() > 0 || (book.is_empty() && live.cost_based() > 0);
        let current = if use_record { on_date } else { &live };
        // 按记录日估值时和快照日比，按现价估值时和今天比。
        let stale = current.stale_price_days(if use_record { latest.date() } else { today });
        let totals = valuation::class_totals(latest, current);
        let mut accounts: Vec<_> = valuation::account_totals(latest, current, None)
            .into_iter()
            .collect();
        accounts.sort_by(|a, b| b.1.value.cmp(&a.1.value).then_with(|| a.0.cmp(&b.0)));
        let movers = valuation::today_movers(latest, book, currency, 5);
        // 首页紧挨净资产，百分比按净资产计，避免把「有行情持仓」的涨跌读成净资产涨跌。
        let daily = valuation::today_pnl(latest, book, currency).against_total(current.net_worth());
        let dividends = valuation::dividend_income(latest, book, currency, today);
        let kpis = self.overview_kpis(points, &shown, current, latest, currency, hidden, cx);
        let chart_color = shown
            .first()
            .zip(shown.last())
            .map_or(muted, |(first, last)| {
                ui::change_color(last.net_worth - first.net_worth, cx)
            });
        let selected = self
            .overview_point
            .and_then(|index| shown.get(index).map(|point| (index, point)));
        let display = selected.map_or(current.net_worth(), |(_, point)| point.net_worth);
        let subtitle = if let Some((index, point)) = selected {
            h_flex()
                .gap_2()
                .child(ui::caption(point.date.to_string(), cx))
                .when_some(
                    index
                        .checked_sub(1)
                        .map(|prior| valuation::change(shown[prior].net_worth, point.net_worth)),
                    |row, (delta, percent)| {
                        row.child(ui::change(delta, percent, currency, hidden, cx))
                    },
                )
        } else {
            h_flex()
                .gap_5()
                .flex_wrap()
                .child(
                    h_flex()
                        .gap_2()
                        .child(ui::caption(t!("overview.today"), cx))
                        .child(if daily.count == 0 {
                            ui::number("—")
                        } else {
                            ui::pnl(daily.amount, daily.percent, currency, hidden, cx)
                        }),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(ui::caption(t!("overview.since_last"), cx))
                        .child(change.map_or_else(
                            || ui::number("—"),
                            |(amount, percent)| ui::change(amount, percent, currency, hidden, cx),
                        )),
                )
                .when(!dividends.rows.is_empty(), |row| {
                    row.child(
                        h_flex()
                            .id("overview-dividends")
                            .test_support()
                            .gap_2()
                            .child(ui::caption(t!("overview.dividends"), cx))
                            .child(ui::amount(dividends.total, currency, hidden))
                            .child(ui::info_tip(
                                "overview-dividends-info",
                                if dividends.missing > 0 {
                                    t!(
                                        "overview.dividends.info_missing",
                                        count = dividends.rows.len(),
                                        missing = dividends.missing
                                    )
                                } else {
                                    t!("overview.dividends.info", count = dividends.rows.len())
                                },
                            )),
                    )
                })
        };

        let (min, max) = shown
            .iter()
            .map(|point| point.net_worth.to_f64().unwrap_or_default())
            .fold((f64::MAX, f64::MIN), |(min, max), amount| {
                (min.min(amount), max.max(amount))
            });
        let padding = ((max - min) * 0.08).max(1.);

        // 待办提醒不再占首屏横幅，收成净资产卡片右上角的一行。
        let attention_chip = (!attention.is_empty()).then(|| {
            let message = attention
                .iter()
                .map(|(_, (_, text, _))| text.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            let kinds: Vec<_> = attention.iter().map(|(kind, _)| *kind).collect();
            let shell = cx.weak_entity();
            h_flex()
                .id("attention")
                .test_support()
                .min_w_0()
                .gap_1()
                .pl_2()
                .rounded_md()
                .bg(cx.theme().warning.opacity(0.08))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size_3p5()
                        .flex_shrink_0()
                        .text_color(cx.theme().warning),
                )
                .child(div().min_w_0().truncate().text_xs().child(message))
                .child(
                    Popover::new("attention-popover")
                        .trigger(
                            Button::new("attention-process")
                                .ghost()
                                .xsmall()
                                .label(t!("overview.attention.handle")),
                        )
                        .content(move |_, _, _| {
                            v_flex().gap_2().children(attention.iter().map(
                                |(kind, (id, text, label))| {
                                    let shell = shell.clone();
                                    let kind = *kind;
                                    h_flex()
                                        .gap_4()
                                        .justify_between()
                                        .child(text.clone())
                                        .child(
                                            Button::new(*id)
                                                .h_8()
                                                .px_3()
                                                .rounded_lg()
                                                .label(label.clone())
                                                .on_click(move |_, window, cx| {
                                                    shell
                                                        .update(cx, |this, cx| match kind {
                                                            AttentionKind::Record(_) => {
                                                                this.new_snapshot(window, cx)
                                                            }
                                                            AttentionKind::Backup(_) => {
                                                                this.export_backup(window, cx)
                                                            }
                                                            AttentionKind::Quotes => {
                                                                this.refresh_market(true, cx)
                                                            }
                                                        })
                                                        .ok();
                                                }),
                                        )
                                },
                            ))
                        }),
                )
                .child(
                    Button::new("attention-close")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .accessibility_label(t!("overview.attention.dismiss"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dismissed_attention.extend(kinds.iter().copied());
                            cx.notify();
                        })),
                )
        });

        v_flex()
            .id("overview-content")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_4()
            .child(
                ui::card(cx)
                    .flex_shrink_0()
                    .gap_3()
                    .child(ui::hero_balance(
                        "net-worth",
                        h_flex()
                            .gap_2()
                            .child(ui::fade_price(
                                ui::display(show(display), cx),
                                self.market.read(cx).price_fade(),
                            ))
                            .when(use_record && selected.is_none(), |row| {
                                row.child(div().size_2().rounded_full().bg(cx.theme().warning))
                            }),
                        show(display),
                        h_flex()
                            .gap_2()
                            .child(ui::caption(t!("overview.net_worth"), cx))
                            .child(
                                Button::new("hero-currency")
                                    .ghost()
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .label(currency.code())
                                    .icon(IconName::ChevronDown)
                                    .dropdown_menu({
                                        let preferences = self.preferences.clone();
                                        move |menu, _, _| {
                                            DisplayCurrency::ALL.into_iter().fold(
                                                menu,
                                                |menu, option| {
                                                    let preferences = preferences.clone();
                                                    menu.item(
                                                        PopupMenuItem::new(option.code())
                                                            .checked(option.fiat() == currency)
                                                            .on_click(move |_, _, cx| {
                                                                preferences.update(
                                                                    cx,
                                                                    |prefs, cx| {
                                                                        prefs.set_currency(
                                                                            option, cx,
                                                                        )
                                                                    },
                                                                );
                                                            }),
                                                    )
                                                },
                                            )
                                        }
                                    }),
                            )
                            .child(ui::info_tip("net-worth-info", {
                                let mut text = t!(
                                    "overview.net_worth.info",
                                    date = latest.date(),
                                    value = show(on_date.net_worth()),
                                    cost_based = live.cost_based(),
                                    missing = live.missing()
                                )
                                .to_string();
                                if use_record {
                                    text.push_str(&t!("overview.net_worth.record_value"));
                                }
                                if let Some(days) = stale {
                                    text.push('\n');
                                    text.push_str(&t!("overview.net_worth.stale", days = days));
                                }
                                text
                            }))
                            .child(div().flex_1())
                            .children(attention_chip),
                        subtitle,
                    ))
                    .when(shown.len() >= 2, |card| {
                        let scrubbing = self.overview_point.is_some();
                        let count = shown.len();
                        let shell = cx.weak_entity();
                        // 终点圆点：位置按图表的比例尺算（顶部留 10px，没有横轴）。
                        let last = shown
                            .last()
                            .map(|point| point.net_worth.to_f64().unwrap_or_default());
                        let (low, high) = (min - padding, max + padding);
                        let end_dot = last.filter(|_| high > low).map(|value| {
                            let y = CHART_TOP
                                + (1. - ((value - low) / (high - low)) as f32)
                                    * (CHART_HEIGHT - CHART_TOP);
                            div()
                                .absolute()
                                .right(px(-4.))
                                .top(px(y - 4.))
                                .size_2()
                                .rounded_full()
                                .bg(chart_color)
                                .border_1()
                                .border_color(cx.theme().secondary)
                        });
                        card.child(ui::scrub_chart(
                            "overview-scrub",
                            div()
                                .id("overview-chart")
                                .test_support()
                                .relative()
                                .h(px(CHART_HEIGHT))
                                .w_full()
                                .children(end_dot.filter(|_| !scrubbing))
                                .child(
                                    AreaChart::new(shown)
                                        .id("net-worth-area")
                                        .x(|p| SharedString::from(p.date.to_string()))
                                        .y(|p| p.net_worth.to_f64().unwrap_or_default())
                                        .stroke(chart_color)
                                        .fill(ui::area_fill(chart_color))
                                        .linear()
                                        .x_axis(false)
                                        .y_axis(false)
                                        .grid(false)
                                        .point_count(count)
                                        .y_domain(min - padding, max + padding)
                                        .y_padding(CHART_TOP, 0.)
                                        // 十字线和圆点跟随鼠标；金额在上面的大数字里，
                                        // 浮层只写日期。
                                        .tooltip_content(|point, _, cx| {
                                            ui::caption(point.date.to_string(), cx)
                                        })
                                        .appear_key(range.key())
                                        .accessibility_label(t!("overview.chart")),
                                ),
                            count,
                            px(0.),
                            move |index, _, cx| {
                                shell
                                    .update(cx, |this, cx| {
                                        if this.overview_point != index {
                                            this.overview_point = index;
                                            cx.notify();
                                        }
                                    })
                                    .ok();
                            },
                        ))
                    })
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                ui::range_chips(
                                    "trend-range",
                                    TrendRange::ALL.map(|option| {
                                        ui::Toggle::new(option.key())
                                            .label(option.label())
                                            .tooltip(option.label())
                                            .checked(option == range)
                                    }),
                                )
                                .on_click(cx.listener(
                                    |this, checked: &Vec<bool>, _, cx| {
                                        if let Some(index) = checked.iter().position(|on| *on) {
                                            this.range = TrendRange::ALL[index];
                                            this.overview_point = None;
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                            .child(ui::caption(t!("overview.chart.points"), cx)),
                    ),
            )
            .child(kpis)
            .child(
                h_flex()
                    .gap_4()
                    .items_stretch()
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(
                        ui::card(cx)
                            .flex_1()
                            .min_w(px(222.))
                            .gap_2()
                            .id("summary-allocation")
                            .test_support()
                            .child(ui::section_header(
                                t!("overview.distribution"),
                                None,
                                None::<gpui_kit::Div>,
                                cx,
                            ))
                            .child({
                                let slices: Vec<_> = totals
                                    .into_iter()
                                    .filter(|(_, value)| *value > Decimal::ZERO)
                                    .map(|(class, value)| {
                                        (class, value, ui::asset_class_color(class, cx))
                                    })
                                    .collect();
                                let assets = current.assets();
                                let chart = PieChart::new(slices.clone())
                                    .id("overview-donut")
                                    .inner_radius_ratio(0.74)
                                    .outer_radius(52.)
                                    .pad_angle(0.035)
                                    .value(|(_, value, _)| value.to_f32().unwrap_or_default())
                                    .color(|(_, _, color)| *color)
                                    .interactive(false);
                                let share = |value: Decimal| {
                                    crate::format::percent(
                                        value / assets * Decimal::ONE_HUNDRED,
                                        false,
                                    )
                                };
                                h_flex()
                                    .items_center()
                                    .gap_4()
                                    .child(
                                        div()
                                            .relative()
                                            .size(px(108.))
                                            .flex_shrink_0()
                                            .child(chart)
                                            .child(
                                                v_flex()
                                                    .absolute()
                                                    .inset_0()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(ui::caption(
                                                        t!("allocation.total_assets"),
                                                        cx,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_features(ui::tabular_numbers())
                                                            .child(if hidden {
                                                                crate::format::HIDDEN.to_owned()
                                                            } else {
                                                                crate::format::compact_tick(
                                                                    assets
                                                                        .to_f64()
                                                                        .unwrap_or_default(),
                                                                )
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(v_flex().flex_1().min_w_0().gap_1().children(
                                        slices.into_iter().map(|(class, value, color)| {
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .text_xs()
                                                .child(
                                                    div()
                                                        .size_2()
                                                        .rounded(px(2.))
                                                        .flex_shrink_0()
                                                        .bg(color),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(40.))
                                                        .truncate()
                                                        .child(ui::asset_class_label(class)),
                                                )
                                                .child(
                                                    ui::number(share(value))
                                                        .text_xs()
                                                        .w(px(48.))
                                                        .flex_shrink_0()
                                                        .text_color(muted),
                                                )
                                        }),
                                    ))
                            })
                            .child(div().flex_1())
                            .child(
                                Button::new("summary-allocation-open")
                                    .ghost()
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .label(t!("overview.distribution.more"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.navigate(Destination::Analysis, window, cx);
                                        this.show_trends_tab(crate::TrendsTab::Allocation, cx);
                                    })),
                            ),
                    )
                    .child(
                        ui::card(cx)
                            .flex_1()
                            .min_w(px(222.))
                            .gap_1()
                            .id("summary-movers")
                            .test_support()
                            .child(ui::section_header(
                                t!("overview.movers"),
                                None,
                                None::<gpui_kit::Div>,
                                cx,
                            ))
                            .when(movers.is_empty(), |card| {
                                card.child(ui::caption(t!("overview.movers.empty"), cx))
                            })
                            .children(movers.into_iter().map(|item| {
                                let code = item.code;
                                let class = if code == "GOLD" {
                                    ui::AssetClass::Gold
                                } else if ledger::Crypto::from_code(&code).is_some() {
                                    ui::AssetClass::Crypto
                                } else {
                                    ui::AssetClass::Stock
                                };
                                let name = if code == "GOLD" {
                                    t!("asset_class.gold").to_string()
                                } else {
                                    code.clone()
                                };
                                Button::new(SharedString::from(format!("summary-mover-{code}")))
                                    .ghost()
                                    .small()
                                    .w_full()
                                    .accessibility_label(name.clone())
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap_2()
                                            .child(ui::asset_avatar(class, &code, "", cx).size_6())
                                            .child(div().flex_1().text_left().child(name))
                                            .child(ui::change_pill(Some(item.percent), cx).py_0()),
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.show_quote(code.clone(), window, cx)
                                    }))
                            }))
                            .child(div().flex_1())
                            .child(
                                Button::new("summary-quotes-open")
                                    .ghost()
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .label(t!("overview.movers.more"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.navigate(Destination::Quotes, window, cx)
                                    })),
                            ),
                    )
                    .child(
                        ui::card(cx)
                            .flex_1()
                            .min_w(px(222.))
                            .gap_1()
                            .id("summary-accounts")
                            .test_support()
                            .child(ui::section_header(
                                t!("overview.accounts"),
                                None,
                                None::<gpui_kit::Div>,
                                cx,
                            ))
                            .children(accounts.into_iter().take(5).map(|(name, total)| {
                                Button::new(SharedString::from(format!("summary-account-{name}")))
                                    .ghost()
                                    .small()
                                    .w_full()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap_2()
                                            .justify_between()
                                            .child(
                                                h_flex()
                                                    .min_w_0()
                                                    .gap_2()
                                                    .when_some(
                                                        ledger.account(&name),
                                                        |row, account| {
                                                            row.child(
                                                                ui::account_avatar(account, cx)
                                                                    .size_5(),
                                                            )
                                                        },
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .child(name.clone()),
                                                    ),
                                            )
                                            .child(ui::amount(total.value, currency, hidden)),
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.show_asset_account(name.clone(), window, cx)
                                    }))
                            }))
                            .child(div().flex_1())
                            .child(
                                Button::new("summary-accounts-open")
                                    .ghost()
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .label(t!("overview.accounts.more"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_all_asset_accounts(window, cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 净资产卡片下面的一排指标：总资产、负债、持仓盈亏、今年以来，前两个和最后一个带迷你走势。
    #[allow(clippy::too_many_arguments)]
    fn overview_kpis(
        &self,
        points: &[valuation::Point],
        shown: &[valuation::Point],
        current: &valuation::Valuation,
        latest: &ledger::Snapshot,
        currency: ledger::Fiat,
        hidden: bool,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let book = self.market.read(cx).book();
        let fade = self.market.read(cx).price_fade();
        let tile = |id: &'static str, label: SharedString| {
            ui::card(cx)
                .id(id)
                .test_support()
                .flex_1()
                .min_w(px(180.))
                .p_4()
                .gap_1()
                .child(ui::caption(label, cx))
        };
        let series = |pick: fn(&valuation::Point) -> Decimal| -> Vec<Decimal> {
            shown.iter().map(pick).collect()
        };
        let spark = |id: &'static str, values: Vec<Decimal>, cx: &gpui_kit::App| {
            let values = if hidden { Vec::new() } else { values };
            div()
                .w(px(84.))
                .flex_shrink_0()
                .child(ui::sparkline(id, &values, cx))
        };
        let amount_row = |value: gpui_kit::Div, spark: gpui_kit::Div| {
            h_flex()
                .justify_between()
                .items_end()
                .gap_2()
                .child(div().min_w_0().child(ui::fade_price(value, fade)))
                .child(spark)
        };

        let pnl = valuation::holding_pnl(latest, book, currency);
        let year = TrendRange::YearToDate.select(points);
        let ytd = year
            .first()
            .zip(year.last())
            .filter(|_| year.len() >= 2)
            .map(|(first, last)| valuation::change(first.net_worth, last.net_worth));
        let ytd_values: Vec<Decimal> = year.iter().map(|point| point.net_worth).collect();

        h_flex()
            .id("overview-kpis")
            .test_support()
            .items_stretch()
            .gap_4()
            .flex_wrap()
            .flex_shrink_0()
            .child(
                tile("overview-kpi-assets", t!("allocation.total_assets").into()).child(
                    amount_row(
                        ui::title_amount(ui::money(current.assets(), currency, hidden), cx),
                        spark("overview-kpi-assets-spark", series(|p| p.assets), cx),
                    ),
                ),
            )
            .child(
                tile(
                    "overview-kpi-liabilities",
                    t!("asset_class.liability").into(),
                )
                // 负债每月随账单起落，迷你走势只是噪声，不画。
                .child(ui::fade_price(
                    ui::title_amount(ui::money(current.liabilities(), currency, hidden), cx),
                    fade,
                )),
            )
            .child(
                tile("overview-kpi-pnl", t!("assets.column.pnl").into()).child(ui::fade_price(
                    ui::pnl_title(pnl, currency, hidden, cx),
                    fade,
                )),
            )
            .child(
                tile("overview-kpi-ytd", t!("overview.kpi.ytd").into()).child(amount_row(
                    match ytd {
                        Some((delta, percent)) => ui::pnl_title(
                            valuation::Pnl {
                                amount: delta,
                                percent,
                                count: 1,
                            },
                            currency,
                            hidden,
                            cx,
                        ),
                        None => ui::title_number("—"),
                    },
                    spark("overview-kpi-ytd-spark", ytd_values, cx),
                )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(date: &str) -> valuation::Point {
        valuation::Point {
            date: date.parse().unwrap(),
            net_worth: Decimal::ONE,
            assets: Decimal::ONE,
            liabilities: Decimal::ZERO,
            missing: 0,
        }
    }

    #[test]
    fn dismissing_backup_survives_the_age_label_changing() {
        let last_backup = Some("2026-10-01".parse().unwrap());
        let kind = AttentionKind::Backup(last_backup);
        let dismissed = [kind];

        for text in ["41 天未备份", "42 天未备份"] {
            assert_eq!(pending_attention([(kind, text)], &dismissed).count(), 0);
        }
        let newer_backup = AttentionKind::Backup(Some("2026-11-15".parse().unwrap()));
        assert_eq!(
            pending_attention(
                [
                    (kind, "42 天未备份"),
                    (AttentionKind::Quotes, "缺行情"),
                    (newer_backup, "31 天未备份")
                ],
                &dismissed
            )
            .map(|(kind, _)| kind)
            .collect::<Vec<_>>(),
            [AttentionKind::Quotes, newer_backup],
        );
    }

    #[test]
    fn year_to_date_starts_from_the_last_record_of_the_previous_year() {
        let points = [
            point("2025-11-30"),
            point("2025-12-31"),
            point("2026-01-31"),
            point("2026-02-28"),
        ];
        let dates: Vec<_> = TrendRange::YearToDate
            .select(&points)
            .iter()
            .map(|point| point.date.to_string())
            .collect();
        assert_eq!(dates, ["2025-12-31", "2026-01-31", "2026-02-28"]);
    }

    #[test]
    fn ranges_end_at_the_latest_snapshot() {
        let points = [
            point("2025-01-01"),
            point("2026-06-01"),
            point("2026-10-15"),
            point("2026-11-30"),
        ];
        assert_eq!(TrendRange::All.select(&points).len(), 4);
        assert_eq!(TrendRange::Year.select(&points).len(), 3);
        assert_eq!(TrendRange::Quarter.select(&points).len(), 2);
        assert!(TrendRange::Quarter.select(&[]).is_empty());
    }
}
