//! 攒钱：卡片网格，点卡片在下方整宽展开详情。

use rust_i18n::t;
use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::component::{
    ActiveTheme as _, IconName,
    button::{Button, ButtonVariants as _},
    chart::AreaChart,
    h_flex,
    progress::ProgressCircle,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use ledger::{Fiat, Ledger};
use market::PriceBook;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use tools::{Goal, Plan, PlanStatus, Progress, Scope, Stored};

use super::common::{
    Field, Form, FormSpec, MenuAction, confirm_delete, decimal_text, empty_state, open_form,
    optional_text, page, page_header, parse_date, parse_decimal, report, row_menu,
    unreadable_notice,
};
use super::{plan_series, today};
use crate::navigation::Destination;
use crate::shell::Shell;
use crate::tools_model::ToolsModel;
use crate::ui;

#[derive(Default)]
pub(crate) struct Filter {
    /// 「已结束」分组是否展开。
    pub ended_open: bool,
}

/// 表单预览要用到的账本和行情。
#[derive(Clone)]
struct Env {
    ledger: Rc<Ledger>,
    book: Rc<PriceBook>,
    hidden: bool,
}

fn status_label(status: PlanStatus) -> String {
    match status {
        PlanStatus::NotStarted => t!("plan.status.not_started"),
        PlanStatus::Active => t!("plan.status.active"),
        PlanStatus::Achieved => t!("plan.status.achieved"),
        PlanStatus::Missed => t!("plan.status.missed"),
    }
    .into_owned()
}

fn scope_label(plan: &Plan) -> String {
    match &plan.scope {
        Scope::NetWorth => t!("overview.net_worth").into_owned(),
        Scope::Accounts(names) => t!("savings.account_count", count = names.len()).into_owned(),
    }
}

fn range_label(plan: &Plan) -> String {
    format!("{} → {} · {}", plan.start, plan.end, scope_label(plan))
}

fn plan_form_fields(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    existing: Option<&Plan>,
    accounts: &[String],
    hidden: bool,
) -> Vec<Field> {
    let today = today();
    let (name, currency, start, end, increase, amount, scope, picked, note) = match existing {
        Some(plan) => (
            plan.name.clone(),
            Fiat::ALL
                .iter()
                .position(|f| *f == plan.currency)
                .unwrap_or(0),
            plan.start,
            plan.end,
            matches!(plan.goal, Goal::Increase(_)),
            decimal_text(plan.goal.amount()),
            usize::from(matches!(plan.scope, Scope::Accounts(_))),
            match &plan.scope {
                Scope::Accounts(names) => accounts.iter().map(|a| names.contains(a)).collect(),
                Scope::NetWorth => vec![false; accounts.len()],
            },
            plan.note.clone().unwrap_or_default(),
        ),
        None => (
            String::new(),
            0,
            today,
            today + chrono::Months::new(12),
            true,
            String::new(),
            0,
            vec![false; accounts.len()],
            String::new(),
        ),
    };
    vec![
        Field::text(
            window,
            cx,
            "name",
            t!("assets.column.name"),
            name,
            t!("savings.name_placeholder"),
        ),
        Field::choice(
            "currency",
            t!("tools.currency"),
            Fiat::ALL.map(|f| f.code()),
            currency,
        ),
        Field::date(window, cx, "start", t!("savings.start"), start.to_string()).half(),
        Field::date(window, cx, "end", t!("savings.end"), end.to_string()).half(),
        Field::choice(
            "goal",
            t!("savings.goal_kind"),
            [t!("savings.goal.increase"), t!("savings.goal.reach")],
            usize::from(!increase),
        ),
        Field::money(
            window,
            cx,
            "amount",
            t!("savings.goal_amount"),
            amount,
            hidden,
        )
        .hint(t!("savings.goal_hint")),
        Field::choice(
            "scope",
            t!("savings.scope"),
            [t!("overview.net_worth"), t!("savings.scope.accounts")],
            scope,
        ),
        Field::multi(
            "accounts",
            t!("pdf.column.account"),
            accounts.to_vec(),
            picked,
        )
        .show_if("scope", 1),
        Field::text(
            window,
            cx,
            "note",
            t!("pdf.column.note"),
            note,
            t!("tools.optional"),
        ),
    ]
}

fn plan_from_form(form: &Form, cx: &gpui_kit::App, accounts: &[String]) -> Result<Plan, String> {
    let amount = parse_decimal(&form.text("amount", cx), &t!("savings.goal_amount"))?;
    let plan = Plan {
        name: form.text("name", cx),
        currency: Fiat::ALL[form.choice("currency")],
        start: parse_date(&form.text("start", cx), &t!("savings.start"))?,
        end: parse_date(&form.text("end", cx), &t!("savings.end"))?,
        goal: if form.choice("goal") == 0 {
            Goal::Increase(amount)
        } else {
            Goal::Reach(amount)
        },
        scope: if form.choice("scope") == 0 {
            Scope::NetWorth
        } else {
            Scope::Accounts(
                form.picked("accounts")
                    .into_iter()
                    .map(|index| accounts[index].clone())
                    .collect(),
            )
        },
        note: optional_text(form.text("note", cx)),
    };
    plan.validate()?;
    Ok(plan)
}

fn preview(env: &Env, accounts: &[String], form: &Form, cx: &gpui_kit::App) -> Option<String> {
    let plan = plan_from_form(form, cx, accounts).ok()?;
    let series = plan_series(&env.ledger, &env.book, &plan);
    let Some((index, after)) = plan.start_index(&series) else {
        return Some(t!("savings.preview.no_records").into_owned());
    };
    let (date, value) = series[index];
    let mut text = t!(
        "savings.preview.start",
        date = date,
        amount = ui::money(value, plan.currency, env.hidden)
    )
    .into_owned();
    if after {
        text.push_str(&t!("savings.preview.after_start"));
    }
    if matches!(plan.goal, Goal::Reach(target) if target < value) {
        text.push_str(&t!("savings.preview.above_goal"));
    }
    Some(text)
}

impl Shell {
    fn plan_env(&self, cx: &gpui_kit::App) -> Env {
        Env {
            ledger: Rc::new(self.ledger.read(cx).ledger().clone()),
            book: Rc::new(self.market.read(cx).book().clone()),
            hidden: self.preferences.read(cx).amounts_hidden(),
        }
    }

    pub(crate) fn open_plan_form(
        &self,
        existing: Option<Stored<Plan>>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let env = self.plan_env(cx);
        let accounts: Vec<String> = env
            .ledger
            .accounts()
            .iter()
            .map(|account| account.name().to_owned())
            .collect();
        let fields = plan_form_fields(
            window,
            cx,
            existing.as_ref().map(|stored| &stored.value),
            &accounts,
            env.hidden,
        );
        let id = existing.as_ref().map(|stored| stored.id);
        let submit_accounts = accounts.clone();
        open_form(
            FormSpec {
                id: "plan",
                title: if id.is_some() {
                    t!("savings.edit")
                } else {
                    t!("savings.new")
                }
                .into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let plan = plan_from_form(form, cx, &submit_accounts)?;
                    ToolsModel::global(cx).update(cx, |model, cx| match id {
                        Some(id) => model.replace_plan(id, plan, cx),
                        None => model.add_plan(plan, cx).map(|_| ()),
                    })
                }),
                preview: Some(Rc::new(move |form, cx| preview(&env, &accounts, form, cx))),
                dialog: false,
            },
            window,
            cx,
        );
    }

    pub(crate) fn savings_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let tools = ToolsModel::global(cx);
        let data = tools.read(cx).snapshot();
        let unreadable = tools.read(cx).unreadable();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let today = today();
        let ledger = self.ledger.read(cx).ledger().clone();
        let book = self.market.read(cx).book().clone();
        let has_records = !ledger.snapshots().is_empty();

        let add = Button::new("plan-new")
            .primary()
            .icon(IconName::Plus)
            .label(t!("savings.new"))
            .on_click(cx.listener(|this, _, window, cx| this.open_plan_form(None, window, cx)));
        let header = page_header(t!("nav.savings"), None, add, cx);

        if data.plans.is_empty() {
            let body = empty_state(
                "savings-empty",
                t!("savings.empty.title"),
                t!("savings.empty.description"),
                t!("savings.new"),
                {
                    let shell = cx.weak_entity();
                    move |window, cx| {
                        shell
                            .update(cx, |this, cx| this.open_plan_form(None, window, cx))
                            .ok();
                    }
                },
                cx,
            );
            return page("savings-page", header, body);
        }

        let mut active = Vec::new();
        let mut finished = Vec::new();
        for stored in &data.plans {
            let series = plan_series(&ledger, &book, &stored.value);
            let progress = stored.value.progress(&series, today);
            // 是否结束只看到期日，金额达成了也留在进行中。
            let ended_plan = today > stored.value.end;
            let entry = (stored.clone(), series, progress);
            if ended_plan {
                finished.push(entry);
            } else {
                active.push(entry);
            }
        }
        let expanded = self
            .tools
            .expanded
            .filter(|(page, _)| *page == Destination::Savings)
            .map(|(_, id)| id);
        let ended_open = self.tools.savings_filter.ended_open
            || expanded.is_some_and(|id| finished.iter().any(|(s, ..)| s.id == id));

        let active_cards: Vec<AnyElement> = active
            .iter()
            .map(|entry| self.plan_card(entry, expanded, hidden, has_records, cx))
            .collect();
        let finished_cards: Vec<AnyElement> = finished
            .iter()
            .map(|entry| self.plan_card(entry, expanded, hidden, has_records, cx))
            .collect();
        let grid = |cards: Vec<AnyElement>| div().grid().grid_cols(2).gap_4().children(cards);
        let detail = expanded.and_then(|id| {
            active
                .iter()
                .chain(finished.iter())
                .find(|(stored, ..)| stored.id == id)
                .map(|(stored, series, progress)| {
                    self.plan_detail(
                        stored,
                        series,
                        progress.as_ref(),
                        hidden,
                        &ledger,
                        &book,
                        cx,
                    )
                })
        });

        let body = v_flex()
            .gap_4()
            .pb_6()
            .children(unreadable_notice(unreadable, cx))
            .child(grid(active_cards))
            .children(detail)
            .when(!finished.is_empty(), |column| {
                column
                    .child(
                        Button::new("savings-ended")
                            .ghost()
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .icon(if ended_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .label(t!("savings.finished", count = finished.len()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tools.savings_filter.ended_open =
                                    !this.tools.savings_filter.ended_open;
                                cx.notify();
                            })),
                    )
                    .when(ended_open, |column| column.child(grid(finished_cards)))
            });
        page("savings-page", header, body)
    }

    fn plan_card(
        &self,
        (stored, _, progress): &(Stored<Plan>, Vec<(NaiveDate, Decimal)>, Option<Progress>),
        expanded: Option<i64>,
        hidden: bool,
        has_records: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plan = &stored.value;
        let id = stored.id;
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let is_expanded = expanded == Some(id);
        let shell = cx.weak_entity();
        let menu = {
            let (edit_shell, delete_shell) = (shell.clone(), shell.clone());
            let edit_target = stored.clone();
            let name = plan.name.clone();
            row_menu(
                SharedString::from(format!("plan-menu-{id}")),
                t!("savings.actions"),
                vec![
                    MenuAction::new(t!("common.edit"), move |window, cx| {
                        let target = edit_target.clone();
                        edit_shell
                            .update(cx, |this, cx| this.open_plan_form(Some(target), window, cx))
                            .ok();
                    }),
                    MenuAction::new(t!("common.delete"), move |window, cx| {
                        let shell = delete_shell.clone();
                        confirm_delete(
                            t!("savings.delete_title", name = name).into_owned(),
                            t!("tools.delete_description"),
                            window,
                            cx,
                            move |window, cx| {
                                let _ = &shell;
                                let result = ToolsModel::global(cx)
                                    .update(cx, |model, cx| model.delete_plan(id, cx));
                                report(result, window, cx);
                            },
                        );
                    })
                    .danger(),
                ],
            )
        };

        let (status, body): (String, AnyElement) = match progress {
            None => (
                t!("savings.no_data").into_owned(),
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(t!("savings.needs_record")),
                    )
                    .child(
                        Button::new(SharedString::from(format!("plan-record-{id}")))
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .outline()
                            .label(t!("savings.add_record"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_editor(None, window, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            Some(progress) => {
                let percent = (progress.fraction * Decimal::ONE_HUNDRED)
                    .round()
                    .to_f32()
                    .unwrap_or_default();
                let gap_text = if progress.gap.is_zero() {
                    t!("savings.on_track").into_owned()
                } else if progress.gap.is_sign_positive() {
                    t!(
                        "savings.ahead_by",
                        amount = ui::money(progress.gap, plan.currency, hidden)
                    )
                    .into_owned()
                } else {
                    t!(
                        "savings.behind_by",
                        amount = ui::money(-progress.gap, plan.currency, hidden)
                    )
                    .into_owned()
                };
                let remaining = (plan.end - today()).num_days().max(0);
                let months = (remaining as f64 / 30.4375).ceil() as i64;
                (
                    status_label(progress.status),
                    h_flex()
                        .gap_4()
                        .items_center()
                        .child(
                            div()
                                .relative()
                                .size(px(64.))
                                .child(
                                    ProgressCircle::new(SharedString::from(format!(
                                        "plan-ring-{id}"
                                    )))
                                    .value(percent)
                                    .color(cx.theme().primary)
                                    .size(px(64.))
                                    .accessibility_label(t!("savings.progress", percent = percent)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_sm()
                                        .child(format!("{percent}%")),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .min_w_0()
                                .child(div().text_sm().child(t!(
                                    "savings.saved_of",
                                    saved = ui::money(progress.saved, plan.currency, hidden),
                                    needed = ui::money(progress.needed, plan.currency, hidden)
                                )))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(ui::change_color(progress.gap, cx))
                                        .child(gap_text),
                                )
                                .child(div().text_xs().text_color(muted).child(
                                    if matches!(progress.status, PlanStatus::Active) {
                                        t!(
                                            "savings.per_month_left",
                                            amount = ui::money(
                                                progress.per_month,
                                                plan.currency,
                                                hidden
                                            ),
                                            months = months
                                        )
                                        .into_owned()
                                    } else {
                                        String::new()
                                    },
                                )),
                        )
                        .into_any_element(),
                )
            }
        };
        let _ = has_records;
        v_flex()
            .id(SharedString::from(format!("plan-card-{id}")))
            .test_support()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(if is_expanded {
                cx.theme().primary
            } else {
                border
            })
            .bg(cx.theme().secondary)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tools.expanded = if is_expanded {
                    None
                } else {
                    Some((Destination::Savings, id))
                };
                cx.notify();
            }))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(ui::plan_avatar(cx.theme().chart_1))
                            .child(
                                div()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .child(plan.name.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(div().text_xs().text_color(muted).child(status))
                            .child(menu),
                    ),
            )
            .child(body)
            .child(div().text_xs().text_color(muted).child(range_label(plan)))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_detail(
        &self,
        stored: &Stored<Plan>,
        series: &[(NaiveDate, Decimal)],
        progress: Option<&Progress>,
        hidden: bool,
        ledger: &Ledger,
        book: &PriceBook,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plan = &stored.value;
        let muted = cx.theme().muted_foreground;
        let currency = plan.currency;
        let missing_accounts: Vec<String> = match &plan.scope {
            Scope::Accounts(names) => names
                .iter()
                .filter(|name| !ledger.accounts().iter().any(|a| a.name() == name.as_str()))
                .cloned()
                .collect(),
            Scope::NetWorth => Vec::new(),
        };
        let records: Vec<(NaiveDate, Decimal)> = series
            .iter()
            .filter(|(date, _)| *date >= plan.start && *date <= plan.end.max(today()))
            .copied()
            .collect();
        let latest_age = series.last().map(|(date, _)| (today() - *date).num_days());
        let current_missing = progress.and_then(|progress| {
            let snapshot = ledger
                .snapshots()
                .iter()
                .find(|s| s.date() == progress.current_date)?;
            let count =
                valuation::value_snapshot(snapshot, book, currency, valuation::Basis::SnapshotDate)
                    .missing();
            (count > 0).then_some(count)
        });
        let stat = |label: std::borrow::Cow<'static, str>, value: String| {
            v_flex()
                .gap_1()
                .child(ui::caption(label, cx))
                .child(ui::number(value).text_left())
        };
        v_flex()
            .id(SharedString::from(format!("plan-detail-{}", stored.id)))
            .test_support()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(cx.theme().secondary)
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(t!("savings.detail", name = plan.name)),
            )
            .when(records.len() > 1, |column| {
                let low = records
                    .iter()
                    .map(|(_, v)| v.to_f64().unwrap_or_default())
                    .fold(f64::MAX, f64::min);
                let high = records
                    .iter()
                    .map(|(_, v)| v.to_f64().unwrap_or_default())
                    .fold(f64::MIN, f64::max);
                let scale = crate::format::NiceScale::new(low, high, 4);
                column.child(
                    div().h_40().child(
                        AreaChart::new(records.clone())
                            .id("plan-trend")
                            .x(|(date, _)| SharedString::from(date.format("%m-%d").to_string()))
                            .y(|(_, value)| value.to_f64().unwrap_or_default())
                            .stroke(cx.theme().chart_1)
                            .linear()
                            .y_axis(!hidden)
                            .y_domain(scale.low, scale.high)
                            .y_tick_count(scale.count())
                            .y_tick_format(crate::format::integer_tick)
                            .interactive(!hidden)
                            .tooltip_value(move |(_, value), _, _| {
                                ui::money(*value, currency, hidden).into()
                            }),
                    ),
                )
            })
            .children(missing_accounts.iter().map(|name| {
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(t!("savings.missing_account", name = name))
            }))
            .when_some(progress, |column, progress| {
                let start_date = if progress.start_after {
                    progress.start_date.format("%m-%d").to_string()
                } else {
                    progress.start_date.to_string()
                };
                column
                    .child(div().text_sm().text_color(muted).child(t!(
                        "savings.start_current",
                        start = ui::money(progress.start_value, currency, hidden),
                        start_date = start_date,
                        current = ui::money(progress.current_value, currency, hidden),
                        current_date = progress.current_date
                    )))
                    .when_some(current_missing, |column, count| {
                        column.child(ui::caption(t!("savings.missing_quotes", count = count), cx))
                    })
                    .when(latest_age.is_some_and(|days| days > 30), |column| {
                        column.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(ui::caption(t!("savings.stale"), cx))
                                .child(
                                    Button::new("plan-update-record")
                                        .ghost()
                                        .h_8()
                                        .px_3()
                                        .rounded_lg()
                                        .label(t!("savings.update_record"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_editor(None, window, cx)
                                        })),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_6()
                            .flex_wrap()
                            .child(stat(
                                t!("pdf.column.goal"),
                                ui::money(progress.goal_value, currency, hidden),
                            ))
                            .child(stat(
                                t!("pdf.column.saved"),
                                ui::money(progress.saved, currency, hidden),
                            ))
                            .child(stat(
                                t!("savings.needed"),
                                ui::money(progress.needed, currency, hidden),
                            ))
                            .child(stat(
                                if progress.gap.is_sign_negative() {
                                    t!("savings.behind")
                                } else {
                                    t!("savings.ahead")
                                },
                                ui::money(progress.gap.abs(), currency, hidden),
                            ))
                            .child(stat(
                                t!("savings.per_month"),
                                ui::money(progress.per_month, currency, hidden),
                            )),
                    )
            })
            .when_some(plan.note.clone(), |column, note| {
                column.child(ui::caption(note, cx))
            })
            .into_any_element()
    }
}
