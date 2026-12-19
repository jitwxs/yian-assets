//! 现金流：以最新快照的现金为起点，按已知收付款推算未来每天的余额。

use std::collections::BTreeSet;

use chrono::NaiveDate;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, button::Button, chart::AreaChart, checkbox::Checkbox, h_flex,
    popover::Popover, v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use ledger::Fiat;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use rust_i18n::t;
use tools::{CashKind, CashMovement, CashSource};

use super::common::{empty_note, page, page_header, unreadable_notice};
use super::{Target, converter, today};
use crate::shell::Shell;
use crate::tools_model::ToolsModel;
use crate::ui;

/// 推算多远。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Horizon {
    Month,
    #[default]
    Quarter,
    HalfYear,
    Year,
}

impl Horizon {
    const ALL: [Self; 4] = [Self::Month, Self::Quarter, Self::HalfYear, Self::Year];

    fn days(self) -> u32 {
        match self {
            Self::Month => 30,
            Self::Quarter => 90,
            Self::HalfYear => 182,
            Self::Year => 365,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Month => t!("cash_flow.horizon.month"),
            Self::Quarter => t!("cash_flow.horizon.quarter"),
            Self::HalfYear => t!("cash_flow.horizon.half"),
            Self::Year => t!("cash_flow.horizon.year"),
        }
        .into()
    }

    fn id(self) -> &'static str {
        match self {
            Self::Month => "cash-flow-30",
            Self::Quarter => "cash-flow-90",
            Self::HalfYear => "cash-flow-182",
            Self::Year => "cash-flow-365",
        }
    }
}

/// 页面的界面状态，只在本次运行里保留。
#[derive(Default)]
pub(crate) struct View {
    horizon: Horizon,
    terms: bool,
    /// 不计入期初现金的账户。
    excluded: BTreeSet<String>,
}

/// 快照里一个账户的现金。
#[derive(Clone)]
struct AccountCash {
    name: String,
    /// 折成显示币种；缺汇率的部分不计。
    value: Decimal,
    missing: usize,
}

/// 明细里的一行。
struct Row {
    movement: CashMovement,
    value: Option<Decimal>,
    first_of_day: bool,
    /// 当天最后一行带上日末余额。
    balance: Option<Decimal>,
}

struct Projection {
    opening: Decimal,
    rows: Vec<Row>,
    /// 从今天起每天的日末余额。
    series: Vec<(NaiveDate, Decimal)>,
    lowest: (NaiveDate, Decimal),
    inflow: Decimal,
    outflow: Decimal,
    missing: usize,
}

impl Projection {
    fn closing(&self) -> Decimal {
        self.series.last().map_or(self.opening, |point| point.1)
    }
}

fn project(
    opening: Decimal,
    movements: Vec<CashMovement>,
    today: NaiveDate,
    days: u32,
    convert: impl Fn(Decimal, Fiat) -> Option<Decimal>,
) -> Projection {
    let mut daily = vec![Decimal::ZERO; days as usize];
    let mut rows: Vec<Row> = Vec::with_capacity(movements.len());
    let (mut inflow, mut outflow, mut missing) = (Decimal::ZERO, Decimal::ZERO, 0);
    let mut balance = opening;
    for movement in movements {
        let value = movement
            .amount()
            .and_then(|amount| convert(amount, movement.currency()));
        match value {
            Some(value) => {
                balance += value;
                if let Some(day) = daily.get_mut((movement.date() - today).num_days() as usize) {
                    *day += value;
                }
                if value.is_sign_negative() {
                    outflow -= value;
                } else {
                    inflow += value;
                }
            }
            None => missing += 1,
        }
        let first_of_day = rows
            .last()
            .is_none_or(|last| last.movement.date() != movement.date());
        if !first_of_day && let Some(last) = rows.last_mut() {
            last.balance = None;
        }
        rows.push(Row {
            movement,
            value,
            first_of_day,
            balance: Some(balance),
        });
    }
    let mut running = opening;
    let series: Vec<_> = daily
        .iter()
        .enumerate()
        .map(|(index, change)| {
            running += change;
            (today + chrono::Days::new(index as u64), running)
        })
        .collect();
    let lowest = series
        .iter()
        .copied()
        .min_by_key(|point| point.1)
        .unwrap_or((today, opening));
    Projection {
        opening,
        rows,
        series,
        lowest,
        inflow,
        outflow,
        missing,
    }
}

fn kind_label(kind: CashKind) -> SharedString {
    match kind {
        CashKind::CardBill => t!("cash_flow.kind.card"),
        CashKind::Recurring => t!("cash_flow.kind.recurring"),
        CashKind::Loan => t!("cash_flow.kind.loan"),
        CashKind::Term => t!("cash_flow.kind.term"),
    }
    .into()
}

fn target(source: &CashSource) -> Target {
    match source {
        CashSource::Liability(id) => Target::Liability(*id),
        CashSource::Term(key) => Target::Term(key.clone()),
    }
}

/// 「01-05 · 23 天后」。
fn dated(date: NaiveDate, today: NaiveDate) -> String {
    format!("{} · {}", date.format("%m-%d"), relative_day(date, today))
}

fn relative_day(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => t!("notifications.today").into_owned(),
        n => t!("notifications.in_days", count = n).into_owned(),
    }
}

fn signed(value: Decimal, currency: Fiat, hidden: bool) -> String {
    let text = ui::money(value.abs(), currency, hidden);
    if value.is_sign_negative() && !value.is_zero() {
        format!("−{text}")
    } else {
        format!("+{text}")
    }
}

// 明细表的列宽，表头和每一行共用。
fn date_lane() -> Div {
    div().w_24().flex_none()
}
fn money_lane() -> Div {
    div().w_32().flex_none()
}

impl Shell {
    /// 最新快照里每个账户的正现金，折成显示币种。
    fn cash_accounts(&self, display: Fiat, cx: &App) -> (Option<NaiveDate>, Vec<AccountCash>) {
        let book = self.market.read(cx).book();
        let convert = converter(book, today(), display);
        let Some(snapshot) = self.ledger.read(cx).ledger().latest() else {
            return (None, Vec::new());
        };
        let mut accounts: Vec<AccountCash> = Vec::new();
        for position in snapshot.positions() {
            let ledger::Holding::Fiat(balance) = position.holding() else {
                continue;
            };
            if balance.amount() <= Decimal::ZERO {
                continue;
            }
            let index = match accounts.iter().position(|a| a.name == position.account()) {
                Some(index) => index,
                None => {
                    accounts.push(AccountCash {
                        name: position.account().to_owned(),
                        value: Decimal::ZERO,
                        missing: 0,
                    });
                    accounts.len() - 1
                }
            };
            match convert(balance.amount(), balance.currency()) {
                Some(value) => accounts[index].value += value,
                None => accounts[index].missing += 1,
            }
        }
        (Some(snapshot.date()), accounts)
    }

    pub(crate) fn cash_flow_page(&self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tools = ToolsModel::global(cx);
        let data = tools.read(cx).snapshot();
        let unreadable = tools.read(cx).unreadable();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let display = self.preferences.read(cx).currency().fiat();
        let book = self.market.read(cx).book().clone();
        let today = today();
        let view = &self.tools.cash_flow;
        let days = view.horizon.days();

        let (snapshot, accounts) = self.cash_accounts(display, cx);
        let included: Vec<&AccountCash> = accounts
            .iter()
            .filter(|account| !view.excluded.contains(&account.name))
            .collect();
        let opening: Decimal = included.iter().map(|account| account.value).sum();
        let opening_missing: usize = included.iter().map(|account| account.missing).sum();
        let terms = if view.terms {
            self.term_dues(cx)
        } else {
            Vec::new()
        };
        let movements = tools::cash_movements(&data, &terms, today, days);
        let projection = project(
            opening,
            movements,
            today,
            days,
            converter(&book, today, display),
        );
        let missing = projection.missing + opening_missing;

        // 页头：标题、口径说明，右侧是推算范围和现金来源。
        let horizon = ui::segmented("cash-flow-horizon")
            .children(Horizon::ALL.map(|horizon| {
                ui::Toggle::new(horizon.id())
                    .label(horizon.label())
                    .checked(horizon == view.horizon)
            }))
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                if let Some(index) = checked.iter().position(|on| *on) {
                    this.tools.cash_flow.horizon = Horizon::ALL[index];
                    cx.notify();
                }
            }));
        let sources = self.cash_sources(&accounts, included.len(), display, hidden, cx);
        let header = page_header(
            t!("nav.cash_flow"),
            snapshot.map(|date| t!("cash_flow.basis", date = date).into_owned()),
            h_flex()
                .gap_2()
                .items_center()
                .child(horizon)
                .child(sources),
            cx,
        );

        let summary = if snapshot.is_some() {
            self.cash_flow_summary(&projection, display, hidden, today, cx)
        } else {
            ui::caption(t!("cash_flow.no_snapshot"), cx)
                .id("cash-flow-no-snapshot")
                .test_support()
                .text_sm()
                .into_any_element()
        };
        let warning = (missing > 0).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size_4()
                        .text_color(cx.theme().warning),
                )
                .child(ui::caption(t!("cash_flow.partial", count = missing), cx).text_sm())
        });
        let chart = (snapshot.is_some() && !hidden && !projection.rows.is_empty())
            .then(|| balance_chart(&projection, display, cx));
        let list = self.cash_flow_list(&projection, snapshot.is_some(), display, hidden, today, cx);

        let body = v_flex()
            .gap_5()
            .pb_6()
            .children(unreadable_notice(unreadable, cx))
            .child(summary)
            .children(warning)
            .children(chart)
            .child(list);
        page("cash-flow-page", header, body)
    }

    /// 「现金来源」按钮和它的弹层：勾选计入期初现金的账户，以及存单是否到期转现金。
    fn cash_sources(
        &self,
        accounts: &[AccountCash],
        selected: usize,
        display: Fiat,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shell = cx.weak_entity();
        let accounts = accounts.to_vec();
        Popover::new("cash-flow-sources")
            .anchor(gpui_kit::Anchor::TopRight)
            .trigger(
                Button::new("cash-flow-sources-button")
                    .outline()
                    .dropdown_caret(true)
                    .label(t!(
                        "cash_flow.sources",
                        selected = selected,
                        total = accounts.len()
                    )),
            )
            .content(move |_, _, cx| {
                let popover = cx.entity().downgrade();
                let (excluded, terms) = shell
                    .upgrade()
                    .map(|shell| {
                        let view = &shell.read(cx).tools.cash_flow;
                        (view.excluded.clone(), view.terms)
                    })
                    .unwrap_or_default();
                let refresh = {
                    let (shell, popover) = (shell.clone(), popover.clone());
                    move |change: &dyn Fn(&mut View), cx: &mut App| {
                        shell
                            .update(cx, |this, cx| {
                                change(&mut this.tools.cash_flow);
                                cx.notify();
                            })
                            .ok();
                        popover.update(cx, |_, cx| cx.notify()).ok();
                    }
                };
                let rows = accounts.iter().enumerate().map(|(index, account)| {
                    let name = account.name.clone();
                    let refresh = refresh.clone();
                    h_flex()
                        .gap_4()
                        .justify_between()
                        .child(
                            Checkbox::new(SharedString::from(format!("cash-account-{index}")))
                                .label(account.name.clone())
                                .checked(!excluded.contains(&account.name))
                                .on_click(move |checked, _, cx| {
                                    let (checked, name) = (*checked, name.clone());
                                    refresh(
                                        &move |view| {
                                            if checked {
                                                view.excluded.remove(&name);
                                            } else {
                                                view.excluded.insert(name.clone());
                                            }
                                        },
                                        cx,
                                    );
                                }),
                        )
                        .child(ui::number(ui::money(account.value, display, hidden)))
                });
                v_flex()
                    .id("cash-flow-sources-content")
                    .test_support()
                    .w_72()
                    .gap_3()
                    .child(ui::caption(t!("cash_flow.sources.title"), cx))
                    .when(accounts.is_empty(), |column| {
                        column.child(div().text_sm().child(t!("cash_flow.sources.none")))
                    })
                    .children(rows)
                    .child(
                        div()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(
                                Checkbox::new("cash-flow-terms")
                                    .label(t!("cash_flow.terms").into_owned())
                                    .checked(terms)
                                    .on_click({
                                        let refresh = refresh.clone();
                                        move |checked, _, cx| {
                                            let checked = *checked;
                                            refresh(&move |view| view.terms = checked, cx);
                                        }
                                    }),
                            ),
                    )
            })
    }

    fn cash_flow_summary(
        &self,
        projection: &Projection,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &App,
    ) -> AnyElement {
        let danger = cx.theme().danger;
        let metric = |label: SharedString, value: String, note: String, negative: bool| {
            v_flex()
                .gap_1()
                .child(ui::caption(label, cx))
                .child(
                    ui::number(value)
                        .text_left()
                        .text_xl()
                        .when(negative && !hidden, |value| value.text_color(danger)),
                )
                .child(ui::caption(note, cx))
        };
        let (low_date, low) = projection.lowest;
        let closing = projection.closing();
        let end = projection.series.last().map_or(today, |point| point.0);
        let net = projection.inflow - projection.outflow;
        let low_note = if low.is_sign_negative() {
            format!(
                "{} · {}",
                dated(low_date, today),
                t!("cash_flow.below_zero")
            )
        } else {
            dated(low_date, today)
        };
        div()
            .id("cash-flow-summary")
            .test_support()
            .child(ui::stat_grid(
                4,
                [
                    metric(
                        t!("cash_flow.opening").into(),
                        ui::money(projection.opening, display, hidden),
                        relative_day(today, today),
                        false,
                    ),
                    metric(
                        t!("cash_flow.lowest").into(),
                        ui::money(low, display, hidden),
                        low_note,
                        low.is_sign_negative(),
                    ),
                    metric(
                        t!("cash_flow.closing").into(),
                        ui::money(closing, display, hidden),
                        dated(end, today),
                        closing.is_sign_negative(),
                    ),
                    metric(
                        t!("cash_flow.net").into(),
                        signed(net, display, hidden),
                        t!(
                            "cash_flow.in_out",
                            inflow = ui::money(projection.inflow, display, hidden),
                            outflow = ui::money(projection.outflow, display, hidden)
                        )
                        .into_owned(),
                        false,
                    ),
                ],
            ))
            .into_any_element()
    }

    fn cash_flow_list(
        &self,
        projection: &Projection,
        balances: bool,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if projection.rows.is_empty() {
            return empty_note(
                "cash-flow-empty",
                t!("cash_flow.empty.title"),
                t!("cash_flow.empty.description"),
                cx,
            );
        }
        let (muted, danger, border) = (
            cx.theme().muted_foreground,
            cx.theme().danger,
            cx.theme().border,
        );
        let heading = h_flex()
            .gap_3()
            .px_2()
            .pb_1()
            .text_xs()
            .text_color(muted)
            .child(date_lane().child(t!("cash_flow.column.date")))
            .child(div().flex_1().child(t!("cash_flow.column.item")))
            .child(
                money_lane()
                    .text_right()
                    .child(t!("cash_flow.column.amount")),
            )
            .when(balances, |row| {
                row.child(
                    money_lane()
                        .text_right()
                        .child(t!("cash_flow.column.balance")),
                )
            });
        let rows = projection.rows.iter().enumerate().map(|(index, row)| {
            let movement = &row.movement;
            let date = movement.date();
            let target = target(movement.source());
            let amount = match row.value {
                Some(value) => ui::number(signed(value, display, hidden)),
                None => match movement.amount() {
                    // 缺汇率：按原币种显示。
                    Some(amount) => ui::number(signed(amount, movement.currency(), hidden)),
                    None => ui::number(t!("cash_flow.unknown")).text_color(muted),
                },
            };
            h_flex()
                .id(SharedString::from(format!("cash-flow-row-{index}")))
                .test_support()
                .gap_3()
                .px_2()
                .py_2()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|style| style.bg(cx.theme().secondary))
                .when(row.first_of_day && index > 0, |row| {
                    row.border_t_1().border_color(border)
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.reveal(target.clone(), window, cx)),
                )
                .child(date_lane().when(row.first_of_day, |lane| {
                    lane.child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_features(ui::tabular_numbers())
                                    .child(date.format("%m-%d").to_string()),
                            )
                            .child(ui::caption(relative_day(date, today), cx)),
                    )
                }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_sm().truncate().child(movement.name().to_owned()))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(ui::caption(kind_label(movement.kind()), cx))
                                .when(movement.overdue(), |line| {
                                    line.child(
                                        div()
                                            .text_xs()
                                            .text_color(danger)
                                            .child(t!("cash_flow.overdue")),
                                    )
                                }),
                        ),
                )
                .child(money_lane().child(amount))
                .when(balances, |line| {
                    line.child(money_lane().children(row.balance.map(|balance| {
                        ui::number(ui::money(balance, display, hidden))
                            .when(balance.is_sign_negative() && !hidden, |text| {
                                text.text_color(danger)
                            })
                    })))
                })
        });
        v_flex()
            .id("cash-flow-list")
            .test_support()
            .gap_2()
            .child(ui::section_header(
                t!("cash_flow.list"),
                Some(projection.rows.len()),
                None::<Div>,
                cx,
            ))
            .child(v_flex().child(heading).children(rows))
            .into_any_element()
    }
}

fn balance_chart(projection: &Projection, display: Fiat, cx: &App) -> AnyElement {
    let values = projection.series.iter().map(|point| point.1);
    let low = values.clone().min().unwrap_or(projection.opening);
    let high = values.max().unwrap_or(projection.opening);
    let scale = crate::format::NiceScale::new(
        low.min(Decimal::ZERO).to_f64().unwrap_or_default(),
        high.to_f64().unwrap_or_default(),
        4,
    );
    let color = cx.theme().chart_1;
    let count = projection.series.len();
    let title = t!("cash_flow.chart", currency = display.code());
    v_flex()
        .gap_2()
        .child(ui::caption(title.clone(), cx))
        .child(
            h_flex()
                .id("cash-flow-balance-plot")
                .test_support()
                .w_full()
                .h_48()
                .items_start()
                .child(
                    div().flex_1().min_w_0().h_full().child(
                        AreaChart::new(projection.series.clone())
                            .id("cash-flow-balance-area")
                            .name(t!("cash_flow.series"))
                            .accessibility_label(title)
                            .x(|point| point.0.format("%m/%d").to_string())
                            .y(|point| point.1.to_f64().unwrap_or_default())
                            .tooltip_title(|point| point.0.to_string().into())
                            .tooltip_value(move |point, _, _| {
                                ui::money(point.1, display, false).into()
                            })
                            .stroke(color)
                            .fill(ui::area_fill(color))
                            .step_after()
                            .point_count(count)
                            .y_axis(false)
                            .y_domain(scale.low, scale.high)
                            .y_tick_count(scale.count())
                            .x_tick_count(6)
                            .reference_line(0.0)
                            .grid(true)
                            .grid_dashed(true)
                            .appear(false),
                    ),
                )
                .child(
                    crate::quotes::value_axis(
                        scale.low,
                        scale.high,
                        192.,
                        &scale.ticks(),
                        scale.step,
                        |value, _| crate::format::compact_tick(value),
                    )
                    .text_color(cx.theme().muted_foreground),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    #[test]
    fn the_projection_tracks_the_lowest_day_and_daily_balances() {
        let mut data = tools::Collection::default();
        data.liabilities.push(tools::Stored {
            id: 1,
            value: tools::Liability::Recurring(tools::Recurring {
                name: "Music".into(),
                category: tools::Category::Subscription,
                platform: Some(tools::Platform::AppStore),
                currency: Fiat::Cny,
                amount: Decimal::from(30),
                cycle: tools::PaymentCycle::Monthly,
                first: date(1, 5),
                end: None,
                auto_pay: true,
                card: None,
                deposit: None,
                payments: Vec::new(),
                note: None,
            }),
        });
        let today = date(1, 1);
        let terms = [tools::TermDue {
            key: "k".into(),
            name: "Deposit".into(),
            amount: Decimal::from(100),
            currency: Fiat::Cny,
            maturity: date(1, 20),
        }];
        let movements = tools::cash_movements(&data, &terms, today, 30);
        let projection = project(Decimal::from(50), movements, today, 30, |amount, _| {
            Some(amount)
        });
        assert_eq!(projection.series.len(), 30);
        assert_eq!(projection.lowest, (date(1, 5), Decimal::from(20)));
        assert_eq!(projection.closing(), Decimal::from(120));
        assert_eq!(projection.inflow, Decimal::from(100));
        assert_eq!(projection.outflow, Decimal::from(30));
        assert!(projection.rows.iter().all(|row| row.first_of_day));
        assert_eq!(projection.rows[0].balance, Some(Decimal::from(20)));
    }
}
