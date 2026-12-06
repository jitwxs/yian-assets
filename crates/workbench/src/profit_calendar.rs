//! 分析 → 走势里的收益日历：按月看每天、按年看每月持仓的行情涨跌。

use rust_i18n::t;
use std::{collections::BTreeMap, ops::RangeInclusive};

use chrono::{Datelike as _, Local, Months, NaiveDate};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, TestSupportExt as _, div, px,
};
use ledger::Fiat;
use rust_decimal::Decimal;

use crate::format;
use crate::shell::Shell;
use crate::ui;

/// 周一到周日的表头。
fn weekdays() -> [SharedString; 7] {
    [
        t!("calendar.weekday.mon").into(),
        t!("calendar.weekday.tue").into(),
        t!("calendar.weekday.wed").into(),
        t!("calendar.weekday.thu").into(),
        t!("calendar.weekday.fri").into(),
        t!("calendar.weekday.sat").into(),
        t!("calendar.weekday.sun").into(),
    ]
}

/// 收益日历看到哪：哪个月份，按月还是按年。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CalendarState {
    /// 月视图正在看的月份（当月 1 号）。`None` 表示本月。
    month: Option<NaiveDate>,
    year_view: bool,
}

fn month_start(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("every month has a first day")
}

fn next_month(month: NaiveDate) -> NaiveDate {
    month + Months::new(1)
}

/// 一段日期里的合计、上涨天数和下跌天数。
fn summarize<'a>(values: impl Iterator<Item = &'a Decimal>) -> (Decimal, usize, usize) {
    values.fold((Decimal::ZERO, 0, 0), |(total, up, down), value| {
        (
            total + value,
            up + usize::from(*value > Decimal::ZERO),
            down + usize::from(*value < Decimal::ZERO),
        )
    })
}

/// 带正负号的金额。隐私模式下只显示圆点。
fn signed(amount: Decimal, currency: Fiat, hidden: bool) -> String {
    if hidden {
        format::HIDDEN.to_owned()
    } else if amount > Decimal::ZERO {
        format!("+{}", ui::money(amount, currency, false))
    } else {
        ui::money(amount, currency, false)
    }
}

/// 日格子里放不下完整金额：取整，带正负号，不带币种符号（合计里有）。
fn signed_short(amount: Decimal, hidden: bool) -> String {
    if hidden {
        return format::HIDDEN.to_owned();
    }
    let rounded = amount.round();
    let digits = format::group_digits(&rounded.abs().to_string());
    if rounded > Decimal::ZERO {
        format!("+{digits}")
    } else if rounded < Decimal::ZERO {
        format!("-{digits}")
    } else {
        "0".to_owned()
    }
}

impl Shell {
    /// 当前看的月份，限制在第一期记录所在月和本月之间。
    fn calendar_month(&self, cx: &App) -> (NaiveDate, NaiveDate, NaiveDate) {
        let this_month = month_start(Local::now().date_naive());
        let first = self
            .ledger
            .read(cx)
            .ledger()
            .snapshots()
            .first()
            .map_or(this_month, |snapshot| month_start(snapshot.date()))
            .min(this_month);
        let month = self
            .trends
            .calendar
            .month
            .unwrap_or(this_month)
            .clamp(first, this_month);
        (month, first, this_month)
    }

    fn shift_calendar(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (month, first, this_month) = self.calendar_month(cx);
        let step = Months::new(1);
        let shifted = if forward {
            month.checked_add_months(step)
        } else {
            month.checked_sub_months(step)
        };
        if let Some(shifted) = shifted {
            self.trends.calendar.month = Some(shifted.clamp(first, this_month));
            cx.notify();
        }
    }

    pub(crate) fn profit_calendar(&self, cx: &mut Context<Self>) -> AnyElement {
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let year_view = self.trends.calendar.year_view;
        let (month, first, this_month) = self.calendar_month(cx);
        let days = crate::valuations::daily_pnl(cx);

        let view = ui::segmented("calendar-view")
            .children([
                ui::Toggle::new("calendar-month")
                    .label(t!("calendar.view.month"))
                    .tooltip(t!("calendar.view.month.tooltip"))
                    .checked(!year_view),
                ui::Toggle::new("calendar-year")
                    .label(t!("calendar.view.year"))
                    .tooltip(t!("calendar.view.year.tooltip"))
                    .checked(year_view),
            ])
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                this.trends.calendar.year_view = checked.get(1).copied().unwrap_or(false);
                cx.notify();
            }));
        let step = |id: &'static str,
                    icon: IconName,
                    label: std::borrow::Cow<'static, str>,
                    enabled: bool,
                    forward: bool| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(label.clone())
                .tooltip(label)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, _, cx| this.shift_calendar(forward, cx)))
        };
        let controls = h_flex().gap_2().child(view).when(!year_view, |row| {
            row.child(step(
                "calendar-previous",
                IconName::ChevronLeft,
                t!("calendar.previous_month"),
                month > first,
                false,
            ))
            .child(
                div()
                    .id("calendar-title")
                    .test_support()
                    .min_w(px(96.))
                    .text_sm()
                    .text_center()
                    .font_features(ui::tabular_numbers())
                    .child(t!(
                        "calendar.month_title",
                        year = month.year(),
                        month = month.month()
                    )),
            )
            .child(step(
                "calendar-next",
                IconName::ChevronRight,
                t!("calendar.next_month"),
                month < this_month,
                true,
            ))
        });

        let body = if days.is_empty() {
            ui::caption(t!("calendar.empty"), cx).into_any_element()
        } else if year_view {
            self.calendar_years(first..=this_month, &days, currency, hidden, cx)
        } else {
            v_flex()
                .gap_4()
                .child(calendar_summary(
                    t!("calendar.month_total"),
                    month..next_month(month),
                    &days,
                    currency,
                    hidden,
                    cx,
                ))
                .child(calendar_month_grid(month, &days, hidden, cx))
                .into_any_element()
        };

        ui::card(cx)
            .id("profit-calendar")
            .test_support()
            .child(
                ui::section_header(t!("calendar.title"), None, Some(controls), cx)
                    .child(ui::info_tip("profit-calendar-info", t!("calendar.info"))),
            )
            .child(body)
            .into_any_element()
    }

    fn calendar_years(
        &self,
        months: RangeInclusive<NaiveDate>,
        days: &BTreeMap<NaiveDate, Decimal>,
        currency: Fiat,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .id("calendar-year-grid")
            .test_support()
            .gap_4()
            .children(
                (months.start().year()..=months.end().year())
                    .rev()
                    .map(|year| {
                        let january =
                            NaiveDate::from_ymd_opt(year, 1, 1).expect("valid calendar year");
                        let first = january.max(*months.start());
                        let last = (january + Months::new(11)).min(*months.end());
                        let cell = |number: u32| {
                            let month = january + Months::new(number - 1);
                            let values = days.range(month..next_month(month));
                            let has_prices = values.clone().next().is_some();
                            let total = values.map(|(_, value)| *value).sum();
                            let amount = if has_prices {
                                signed(total, currency, hidden)
                            } else {
                                "—".to_owned()
                            };
                            Button::new(SharedString::from(format!(
                                "calendar-month-{}",
                                month.format("%Y-%m")
                            )))
                            .outline()
                            .flex_1()
                            .min_w_0()
                            .h_16()
                            .disabled(!months.contains(&month))
                            .accessibility_label(t!(
                                "calendar.year.month_label",
                                year = year,
                                month = number,
                                amount = amount
                            ))
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .items_start()
                                    .child(ui::caption(
                                        t!("calendar.year.month", month = number),
                                        cx,
                                    ))
                                    .child(
                                        ui::number(amount).text_color(ui::change_color(total, cx)),
                                    ),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.trends.calendar = CalendarState {
                                        month: Some(month),
                                        year_view: false,
                                    };
                                    cx.notify();
                                },
                            ))
                        };
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t!("calendar.year.title", year = year)),
                                    )
                                    .child(calendar_summary(
                                        t!("calendar.year_total"),
                                        first..next_month(last),
                                        days,
                                        currency,
                                        hidden,
                                        cx,
                                    )),
                            )
                            .child(h_flex().gap_2().children((1..=6).map(&cell)))
                            .child(h_flex().gap_2().children((7..=12).map(cell)))
                    }),
            )
            .into_any_element()
    }
}

fn day_counts(up: usize, down: usize) -> String {
    t!("calendar.day_counts", up = up, down = down).to_string()
}

fn calendar_summary(
    label: std::borrow::Cow<'static, str>,
    period: std::ops::Range<NaiveDate>,
    days: &BTreeMap<NaiveDate, Decimal>,
    currency: Fiat,
    hidden: bool,
    cx: &App,
) -> Div {
    let (total, up, down) = summarize(days.range(period).map(|(_, value)| value));
    h_flex()
        .gap_3()
        .items_baseline()
        .child(ui::caption(label, cx))
        .child(
            ui::number(signed(total, currency, hidden))
                .text_base()
                .text_color(ui::change_color(total, cx)),
        )
        .child(ui::caption(day_counts(up, down), cx))
}

fn calendar_month_grid(
    month: NaiveDate,
    days: &BTreeMap<NaiveDate, Decimal>,
    hidden: bool,
    cx: &App,
) -> AnyElement {
    let today = Local::now().date_naive();
    let theme = cx.theme();
    let (background, primary, muted) = (theme.background, theme.primary, theme.muted_foreground);
    let lead = month.weekday().num_days_from_monday() as usize;
    let length = (next_month(month) - month).num_days() as usize;
    let mut slots: Vec<Option<NaiveDate>> = vec![None; lead];
    slots
        .extend((0..length).map(|offset| month.checked_add_days(chrono::Days::new(offset as u64))));
    slots.resize(slots.len().div_ceil(7) * 7, None);

    let cell = |slot: Option<NaiveDate>| -> Div {
        let base = v_flex()
            .flex_1()
            .min_w_0()
            .h(px(56.))
            .px_2()
            .py_1()
            .gap_1()
            .rounded(px(8.));
        let Some(date) = slot else {
            return base;
        };
        let value = days.get(&date).copied();
        base.bg(background)
            .when(date == today, |cell| cell.border_1().border_color(primary))
            .child(ui::caption(
                if date == today {
                    t!("calendar.today", day = date.day()).to_string()
                } else {
                    date.day().to_string()
                },
                cx,
            ))
            .children(value.map(|value| {
                ui::number(signed_short(value, hidden))
                    .text_xs()
                    .text_color(ui::change_color(value, cx))
            }))
            .when(date > today, |cell| cell.text_color(muted).opacity(0.5))
    };
    v_flex()
        .id("calendar-month-grid")
        .test_support()
        .gap_1()
        .child(
            h_flex()
                .gap_1()
                .children(weekdays().map(|day| ui::caption(day, cx).flex_1().text_center())),
        )
        .children(slots.chunks(7).map(|week| {
            h_flex()
                .gap_1()
                .children(week.iter().map(|slot| cell(*slot)))
        }))
        .into_any_element()
}
