//! 负债：还款日历在先，信用卡、房租、贷款三类分区。

use rust_i18n::t;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use chrono::{Datelike, NaiveDate};
use gpui_kit::component::{
    ActiveTheme as _, IconName,
    button::{Button, ButtonVariants as _},
    chart::{AreaChart, BarChart},
    h_flex,
    progress::Progress,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use ledger::Fiat;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use tools::{
    CardStatus, CreditCard, Due, DueKind, DueRule, Liability, Loan, LoanKind, Rent, RentCycle,
    Repayment, Stored,
};

use super::common::{
    Field, Form, FormSpec, MenuAction, confirm_delete, decimal_text, empty_note, menu_button,
    open_form, optional_text, page, page_header, parse_date, parse_day, parse_decimal,
    parse_optional_date, parse_optional_decimal, report, row_menu, unreadable_notice,
};
use super::{converter, today};
use crate::navigation::Destination;
use crate::shell::Shell;
use crate::tools_model::ToolsModel;
use crate::ui;

#[derive(Default)]
pub(crate) struct Filter {
    /// 日历是否展开全部。
    pub calendar_all: bool,
    cash_flow_open: bool,
    cash_flow_terms: bool,
    cash_flow_excluded: BTreeSet<String>,
}

const CALENDAR_ROWS: usize = 8;

fn edit(
    id: i64,
    change: impl FnOnce(&mut Liability) -> Result<(), String>,
    cx: &mut gpui_kit::App,
) -> Result<(), String> {
    ToolsModel::global(cx).update(cx, |model, cx| model.edit_liability(id, change, cx))
}

fn card_status_text(card: &CreditCard, today: NaiveDate) -> (String, bool) {
    let state = card.state(today);
    match state.status {
        CardStatus::NotBilled => (
            t!(
                "liabilities.not_billed",
                date = state.statement.format("%m-%d")
            )
            .into_owned(),
            false,
        ),
        CardStatus::NeedsBill => (t!("liabilities.needs_bill").into_owned(), false),
        CardStatus::Due => (String::new(), false),
        CardStatus::Paid => (t!("liabilities.paid").into_owned(), false),
        CardStatus::Overdue => (t!("liabilities.overdue").into_owned(), true),
    }
}

fn days_text(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => t!("notifications.today").into_owned(),
        n if n > 0 => t!("notifications.in_days", count = n).into_owned(),
        n => t!("liabilities.overdue_days", count = -n).into_owned(),
    }
}

/// 日历里的一行。
struct CalendarRow {
    due: Due,
    id: i64,
    name: String,
}

fn parse_months(text: &str) -> Result<u32, String> {
    let text = text.trim();
    let years = text
        .strip_suffix('年') // i18n-ignore
        .or_else(|| text.strip_suffix(['y', 'Y']));
    let (number, factor) = match years {
        Some(years) => (years.trim(), 12),
        None => (text, 1),
    };
    number
        .parse::<u32>()
        .ok()
        .map(|n| n * factor)
        .ok_or_else(|| t!("liabilities.months_format").into_owned())
}

// ---------------------------------------------------------------- 表单

fn card_fields(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    base: Option<&CreditCard>,
    hidden: bool,
) -> Vec<Field> {
    // 两种规则各有自己的输入框；切换规则时另一个保留默认值，不互相串。
    let (rule, day, days) = match base.map(|c| c.due) {
        Some(DueRule::AfterStatement(n)) => (1, 8, n),
        Some(DueRule::FixedDay(d)) => (0, d, 20),
        None => (0, 8, 20),
    };
    vec![
        Field::text(
            window,
            cx,
            "name",
            t!("assets.column.name"),
            base.map_or_else(String::new, |c| c.name.clone()),
            t!("liabilities.card_placeholder"),
        ),
        Field::text(
            window,
            cx,
            "last4",
            t!("liabilities.last4"),
            base.and_then(|c| c.last4.clone()).unwrap_or_default(),
            t!("tools.optional"),
        )
        .half(),
        Field::choice(
            "currency",
            t!("tools.currency"),
            Fiat::ALL.map(|f| f.code()),
            base.and_then(|c| Fiat::ALL.iter().position(|f| *f == c.currency))
                .unwrap_or(0),
        )
        .half(),
        Field::money(
            window,
            cx,
            "limit",
            t!("field.limit_label"),
            base.map_or_else(String::new, |c| decimal_text(c.limit)),
            hidden,
        ),
        Field::text(
            window,
            cx,
            "statement_day",
            t!("liabilities.statement_day_field"),
            base.map_or("1".to_owned(), |c| c.statement_day.to_string()),
            "1–31",
        ),
        Field::choice(
            "rule",
            t!("liabilities.due_rule"),
            [t!("liabilities.rule.fixed"), t!("liabilities.rule.after")],
            rule,
        ),
        Field::text(
            window,
            cx,
            "due_day",
            t!("liabilities.due_day_field"),
            day.to_string(),
            "1–31",
        )
        .show_if("rule", 0),
        Field::text(
            window,
            cx,
            "due_days",
            t!("liabilities.due_days_field"),
            days.to_string(),
            "1–60",
        )
        .show_if("rule", 1),
        Field::switch(
            "auto_pay",
            t!("liabilities.auto_pay"),
            base.is_some_and(|c| c.auto_pay),
        ),
        Field::text(
            window,
            cx,
            "note",
            t!("pdf.column.note"),
            base.and_then(|c| c.note.clone()).unwrap_or_default(),
            t!("tools.optional"),
        ),
    ]
}

fn card_from_form(
    form: &Form,
    cx: &gpui_kit::App,
    base: Option<&CreditCard>,
) -> Result<CreditCard, String> {
    let due = if form.choice("rule") == 0 {
        DueRule::FixedDay(parse_day(
            &form.text("due_day", cx),
            &t!("liabilities.due_day"),
        )?)
    } else {
        DueRule::AfterStatement(
            form.text("due_days", cx)
                .parse::<u32>()
                .map_err(|_| t!("liabilities.due_days_invalid").into_owned())?,
        )
    };
    let card = CreditCard {
        name: form.text("name", cx),
        last4: optional_text(form.text("last4", cx)),
        currency: Fiat::ALL[form.choice("currency")],
        limit: parse_decimal(&form.text("limit", cx), &t!("field.limit_label"))?,
        statement_day: parse_day(
            &form.text("statement_day", cx),
            &t!("liabilities.statement_day"),
        )?,
        due,
        auto_pay: form.on("auto_pay"),
        bills: base.map_or_else(Vec::new, |c| c.bills.clone()),
        note: optional_text(form.text("note", cx)),
    };
    Liability::CreditCard(card.clone()).validate()?;
    Ok(card)
}

fn rent_fields(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    base: Option<&Rent>,
    hidden: bool,
) -> Vec<Field> {
    let today = today();
    vec![
        Field::text(
            window,
            cx,
            "name",
            t!("assets.column.name"),
            base.map_or_else(String::new, |r| r.name.clone()),
            t!("liabilities.rent_placeholder"),
        ),
        Field::money(
            window,
            cx,
            "amount",
            t!("tools.period_amount"),
            base.map_or_else(String::new, |r| decimal_text(r.amount)),
            hidden,
        )
        .half(),
        Field::choice(
            "currency",
            t!("tools.currency"),
            Fiat::ALL.map(|f| f.code()),
            base.and_then(|r| Fiat::ALL.iter().position(|f| *f == r.currency))
                .unwrap_or(0),
        )
        .half(),
        Field::choice(
            "cycle",
            t!("liabilities.pay_cycle"),
            RentCycle::ALL.map(|c| c.label()),
            base.and_then(|r| RentCycle::ALL.iter().position(|c| *c == r.cycle))
                .unwrap_or(0),
        ),
        Field::text(
            window,
            cx,
            "pay_day",
            t!("liabilities.pay_day_field"),
            base.map_or("1".to_owned(), |r| r.pay_day.to_string()),
            "1–31",
        ),
        Field::date(
            window,
            cx,
            "lease_start",
            t!("liabilities.lease_start"),
            base.map_or(today, |r| r.lease_start).to_string(),
        )
        .half(),
        Field::date(
            window,
            cx,
            "lease_end",
            t!("liabilities.lease_end"),
            base.and_then(|r| r.lease_end)
                .map(|d| d.to_string())
                .unwrap_or_default(),
        )
        .half(),
        Field::money(
            window,
            cx,
            "deposit",
            t!("liabilities.deposit"),
            base.and_then(|r| r.deposit)
                .map(decimal_text)
                .unwrap_or_default(),
            hidden,
        ),
        Field::switch(
            "auto_pay",
            t!("liabilities.auto_debit"),
            base.is_some_and(|r| r.auto_pay),
        ),
        Field::text(
            window,
            cx,
            "note",
            t!("pdf.column.note"),
            base.and_then(|r| r.note.clone()).unwrap_or_default(),
            t!("tools.optional"),
        ),
    ]
}

fn rent_from_form(form: &Form, cx: &gpui_kit::App, base: Option<&Rent>) -> Result<Rent, String> {
    let rent = Rent {
        name: form.text("name", cx),
        currency: Fiat::ALL[form.choice("currency")],
        amount: parse_decimal(&form.text("amount", cx), &t!("tools.period_amount"))?,
        cycle: RentCycle::ALL[form.choice("cycle")],
        pay_day: parse_day(&form.text("pay_day", cx), &t!("liabilities.pay_day"))?,
        lease_start: parse_date(
            &form.text("lease_start", cx),
            &t!("liabilities.lease_start"),
        )?,
        lease_end: parse_optional_date(&form.text("lease_end", cx), &t!("liabilities.lease_end"))?,
        deposit: parse_optional_decimal(&form.text("deposit", cx), &t!("liabilities.deposit"))?,
        auto_pay: form.on("auto_pay"),
        payments: base.map_or_else(Vec::new, |r| r.payments.clone()),
        note: optional_text(form.text("note", cx)),
    };
    Liability::Rent(rent.clone()).validate()?;
    Ok(rent)
}

fn loan_fields(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    base: Option<&Loan>,
    hidden: bool,
) -> Vec<Field> {
    let today = today();
    vec![
        Field::text(
            window,
            cx,
            "name",
            t!("assets.column.name"),
            base.map_or_else(String::new, |l| l.name.clone()),
            t!("liabilities.loan_placeholder"),
        ),
        Field::choice(
            "kind",
            t!("pdf.column.type"),
            LoanKind::ALL.map(|k| k.label()),
            base.and_then(|l| LoanKind::ALL.iter().position(|k| *k == l.kind))
                .unwrap_or(0),
        ),
        Field::text(
            window,
            cx,
            "group",
            t!("liabilities.group"),
            base.and_then(|l| l.group.clone()).unwrap_or_default(),
            t!("liabilities.group_placeholder"),
        ),
        Field::money(
            window,
            cx,
            "principal",
            t!("assets.term.principal"),
            base.map_or_else(String::new, |l| decimal_text(l.principal)),
            hidden,
        )
        .half(),
        Field::choice(
            "currency",
            t!("tools.currency"),
            Fiat::ALL.map(|f| f.code()),
            base.and_then(|l| Fiat::ALL.iter().position(|f| *f == l.currency))
                .unwrap_or(0),
        )
        .half(),
        Field::text(
            window,
            cx,
            "rate",
            t!("liabilities.rate_field"),
            base.map_or_else(String::new, |l| decimal_text(l.annual_rate)),
            "3.10",
        )
        .half(),
        Field::text(
            window,
            cx,
            "months",
            t!("liabilities.months"),
            base.map_or_else(String::new, |l| l.months.to_string()),
            t!("liabilities.months_placeholder"),
        )
        .half(),
        Field::choice(
            "method",
            t!("liabilities.method"),
            Repayment::ALL.map(|m| m.label()),
            base.and_then(|l| Repayment::ALL.iter().position(|m| *m == l.method))
                .unwrap_or(0),
        ),
        Field::date(
            window,
            cx,
            "first",
            t!("liabilities.first_payment"),
            base.map_or(today, |l| l.first_payment).to_string(),
        ),
        Field::text(
            window,
            cx,
            "note",
            t!("pdf.column.note"),
            base.and_then(|l| l.note.clone()).unwrap_or_default(),
            t!("tools.optional"),
        ),
    ]
}

fn loan_from_form(form: &Form, cx: &gpui_kit::App) -> Result<Loan, String> {
    let loan = Loan {
        name: form.text("name", cx),
        kind: LoanKind::ALL[form.choice("kind")],
        group: optional_text(form.text("group", cx)),
        currency: Fiat::ALL[form.choice("currency")],
        principal: parse_decimal(&form.text("principal", cx), &t!("assets.term.principal"))?,
        annual_rate: parse_decimal(&form.text("rate", cx), &t!("liabilities.rate"))?,
        months: parse_months(&form.text("months", cx))?,
        method: Repayment::ALL[form.choice("method")],
        first_payment: parse_date(&form.text("first", cx), &t!("liabilities.first_payment"))?,
        note: optional_text(form.text("note", cx)),
    };
    Liability::Loan(loan.clone()).validate()?;
    Ok(loan)
}

#[derive(Clone, Copy)]
enum Kind {
    Card,
    Rent,
    Loan,
}

impl Shell {
    fn open_liability_form(
        &self,
        kind: Kind,
        existing: Option<Stored<Liability>>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let hidden = self.preferences.read(cx).amounts_hidden();
        let id = existing.as_ref().map(|s| s.id);
        let base = existing.map(|s| s.value);
        let (title, form_id, fields) = match (kind, base.as_ref()) {
            (Kind::Card, Some(Liability::CreditCard(c))) => (
                t!("liabilities.edit_card"),
                "card",
                card_fields(window, cx, Some(c), hidden),
            ),
            (Kind::Card, _) => (
                t!("liabilities.add_card"),
                "card",
                card_fields(window, cx, None, hidden),
            ),
            (Kind::Rent, Some(Liability::Rent(r))) => (
                t!("liabilities.edit_rent"),
                "rent",
                rent_fields(window, cx, Some(r), hidden),
            ),
            (Kind::Rent, _) => (
                t!("liabilities.add_rent"),
                "rent",
                rent_fields(window, cx, None, hidden),
            ),
            (Kind::Loan, Some(Liability::Loan(l))) => (
                t!("liabilities.edit_loan"),
                "loan",
                loan_fields(window, cx, Some(l), hidden),
            ),
            (Kind::Loan, _) => (
                t!("liabilities.add_loan"),
                "loan",
                loan_fields(window, cx, None, hidden),
            ),
        };
        let preview: Option<super::common::Preview> = matches!(kind, Kind::Loan).then(|| {
            let preview: super::common::Preview = Rc::new(move |form, cx| {
                let loan = loan_from_form(form, cx).ok()?;
                Some(
                    t!(
                        "liabilities.loan_preview",
                        payment = ui::money(loan.first_payment_amount(), loan.currency, hidden),
                        interest = ui::money(loan.total_interest(), loan.currency, hidden)
                    )
                    .into_owned(),
                )
            });
            preview
        });
        open_form(
            FormSpec {
                id: form_id,
                title: title.into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let liability = match kind {
                        Kind::Card => Liability::CreditCard(card_from_form(
                            form,
                            cx,
                            match &base {
                                Some(Liability::CreditCard(c)) => Some(c),
                                _ => None,
                            },
                        )?),
                        Kind::Rent => Liability::Rent(rent_from_form(
                            form,
                            cx,
                            match &base {
                                Some(Liability::Rent(r)) => Some(r),
                                _ => None,
                            },
                        )?),
                        Kind::Loan => Liability::Loan(loan_from_form(form, cx)?),
                    };
                    match id {
                        Some(id) => edit(
                            id,
                            |current| {
                                *current = liability;
                                Ok(())
                            },
                            cx,
                        ),
                        None => ToolsModel::global(cx).update(cx, |model, cx| {
                            model.add_liability(liability, cx).map(|_| ())
                        }),
                    }
                }),
                preview,
                dialog: false,
            },
            window,
            cx,
        );
    }

    fn open_bill_form(
        &self,
        stored: Stored<Liability>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let Liability::CreditCard(card) = &stored.value else {
            return;
        };
        let hidden = self.preferences.read(cx).amounts_hidden();
        let id = stored.id;
        let statement = card.latest_statement(today());
        let fields = vec![
            Field::date(
                window,
                cx,
                "statement",
                t!("liabilities.statement_day"),
                statement.to_string(),
            ),
            Field::money(
                window,
                cx,
                "amount",
                t!("field.bill_amount_label"),
                String::new(),
                hidden,
            ),
            Field::money(
                window,
                cx,
                "minimum",
                t!("field.minimum_payment_label"),
                String::new(),
                hidden,
            ),
        ];
        open_form(
            FormSpec {
                id: "bill",
                title: t!("liabilities.bill_title", name = card.name).into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let statement = parse_date(
                        &form.text("statement", cx),
                        &t!("liabilities.statement_day"),
                    )?;
                    let amount =
                        parse_decimal(&form.text("amount", cx), &t!("field.bill_amount_label"))?;
                    let minimum = parse_optional_decimal(
                        &form.text("minimum", cx),
                        &t!("field.minimum_payment_label"),
                    )?;
                    edit(
                        id,
                        |liability| match liability {
                            Liability::CreditCard(card) => {
                                card.set_bill(statement, amount, minimum);
                                Ok(())
                            }
                            _ => Err(t!("liabilities.not_card").into_owned()),
                        },
                        cx,
                    )
                }),
                preview: None,
                dialog: true,
            },
            window,
            cx,
        );
    }

    fn mark_settled(
        &self,
        id: i64,
        due_date: NaiveDate,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let today = today();
        let result = edit(
            id,
            |liability| match liability {
                Liability::CreditCard(card) => {
                    // 只标还款日为 `due_date` 的那一期，调用处决定是哪期。
                    if card.settle_due(due_date, today) {
                        Ok(())
                    } else {
                        Err(t!("liabilities.nothing_due").into_owned())
                    }
                }
                Liability::Rent(rent) => {
                    let index = if due_date < today {
                        rent.overdue_period(today)
                    } else {
                        rent.next_period(today)
                    };
                    match index {
                        Some(index) => {
                            rent.mark_paid(index, today);
                            Ok(())
                        }
                        None => Err(t!("liabilities.nothing_to_mark").into_owned()),
                    }
                }
                Liability::Loan(_) => Err(t!("liabilities.loan_auto").into_owned()),
            },
            cx,
        );
        report(result, window, cx);
    }

    fn liability_menu(
        &self,
        stored: &Stored<Liability>,
        kind: Kind,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shell = cx.weak_entity();
        let id = stored.id;
        let (edit_shell, target) = (shell.clone(), stored.clone());
        let name = stored.value.name().to_owned();
        let mut actions = vec![MenuAction::new(t!("common.edit"), move |window, cx| {
            let target = target.clone();
            edit_shell
                .update(cx, |this, cx| {
                    this.open_liability_form(kind, Some(target), window, cx)
                })
                .ok();
        })];
        match &stored.value {
            Liability::CreditCard(card) => {
                let (bill_shell, target) = (shell.clone(), stored.clone());
                actions.insert(
                    0,
                    MenuAction::new(t!("liabilities.fill_bill"), move |window, cx| {
                        let target = target.clone();
                        bill_shell
                            .update(cx, |this, cx| this.open_bill_form(target, window, cx))
                            .ok();
                    }),
                );
                if let Some(statement) = card.payable_statement(today()) {
                    let pay_shell = shell.clone();
                    let due = card.due_of(statement);
                    actions.insert(
                        1,
                        MenuAction::new(t!("liabilities.mark_paid"), move |window, cx| {
                            pay_shell
                                .update(cx, |this, cx| this.mark_settled(id, due, window, cx))
                                .ok();
                        }),
                    );
                }
            }
            Liability::Rent(rent) => {
                if rent.overdue_period(today()).is_some() || rent.next_period(today()).is_some() {
                    let pay_shell = shell.clone();
                    actions.insert(
                        0,
                        MenuAction::new(t!("liabilities.mark_paid_rent"), move |window, cx| {
                            pay_shell
                                .update(cx, |this, cx| this.mark_settled(id, today(), window, cx))
                                .ok();
                        }),
                    );
                }
            }
            Liability::Loan(_) => {}
        }
        actions.push(
            MenuAction::new(t!("common.delete"), move |window, cx| {
                confirm_delete(
                    t!("liabilities.delete_title", name = name).into_owned(),
                    t!("tools.delete_description"),
                    window,
                    cx,
                    move |window, cx| {
                        let result =
                            ToolsModel::global(cx).update(cx, |m, cx| m.delete_liability(id, cx));
                        report(result, window, cx);
                    },
                );
            })
            .danger(),
        );
        row_menu(
            SharedString::from(format!("liability-menu-{id}")),
            t!("liabilities.actions"),
            actions,
        )
    }

    // ------------------------------------------------------------ 页面

    pub(crate) fn liabilities_page(&self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tools = ToolsModel::global(cx);
        let data = tools.read(cx).snapshot();
        let unreadable = tools.read(cx).unreadable();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let display = self.preferences.read(cx).currency().fiat();
        let book = self.market.read(cx).book().clone();
        let today = today();
        let convert = converter(&book, today, display);
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);

        let shell = cx.weak_entity();
        let add_actions = {
            let make = |label: std::borrow::Cow<'static, str>, kind: Kind| {
                let shell = shell.clone();
                MenuAction::new(label, move |window, cx| {
                    shell
                        .update(cx, |this, cx| {
                            this.open_liability_form(kind, None, window, cx)
                        })
                        .ok();
                })
            };
            vec![
                make(t!("liability.credit_card"), Kind::Card),
                make(t!("liability.rent"), Kind::Rent),
                make(t!("liabilities.loans"), Kind::Loan),
            ]
        };
        let header_button = Button::new("liability-new")
            .primary()
            .icon(IconName::Plus)
            .label(t!("common.add"));
        let header = page_header(
            t!("nav.liabilities"),
            None,
            menu_button(header_button, add_actions),
            cx,
        );

        let cash_flow = self.cash_flow_calendar(&data, today, display, hidden, &convert, cx);
        if data.liabilities.is_empty() {
            let body = empty_note(
                "liabilities-empty",
                t!("liabilities.empty.title"),
                t!("liabilities.empty.description"),
                cx,
            );
            return page(
                "liabilities-page",
                header,
                v_flex().gap_5().child(cash_flow).child(body),
            );
        }

        // 汇总与日历
        let total: Decimal = data
            .liabilities
            .iter()
            .filter_map(|s| convert(s.value.owed(today), s.value.currency()))
            .sum();
        let mut calendar: Vec<CalendarRow> = Vec::new();
        for stored in &data.liabilities {
            for due in stored.value.dues(today) {
                if due.settled && !(due.kind == DueKind::Card && due.date >= today) {
                    continue;
                }
                if due.settled || (due.date - today).num_days() > 30 {
                    continue;
                }
                calendar.push(CalendarRow {
                    due,
                    id: stored.id,
                    name: stored.value.name().to_owned(),
                });
            }
        }
        // 同一组合贷同日合并成一行。
        let mut merged: Vec<CalendarRow> = Vec::new();
        for row in calendar {
            let group = data
                .liabilities
                .iter()
                .find(|s| s.id == row.id)
                .and_then(|s| match &s.value {
                    Liability::Loan(loan) => loan.group.clone(),
                    _ => None,
                });
            if let Some(group) = group
                && let Some(existing) = merged.iter_mut().find(|m| {
                    m.due.date == row.due.date && m.due.kind == DueKind::Loan && m.name == group
                })
            {
                existing.due.amount = match (existing.due.amount, row.due.amount) {
                    (Some(a), Some(b)) if existing.due.currency == row.due.currency => Some(a + b),
                    (a, _) => a,
                };
                continue;
            }
            let name = match data
                .liabilities
                .iter()
                .find(|s| s.id == row.id)
                .map(|s| &s.value)
            {
                Some(Liability::Loan(Loan {
                    group: Some(group), ..
                })) => group.clone(),
                _ => row.name.clone(),
            };
            merged.push(CalendarRow { name, ..row });
        }
        let mut calendar = merged;
        calendar.sort_by_key(|row| (!row.due.overdue(today), row.due.date));

        let month_due: Decimal = calendar
            .iter()
            .filter(|r| r.due.date.year() == today.year() && r.due.date.month() == today.month())
            .filter_map(|r| r.due.amount.and_then(|a| convert(a, r.due.currency)))
            .sum();
        let next = calendar.iter().min_by_key(|r| r.due.date);
        let ledger_note = {
            let model = self.ledger.read(cx);
            model.ledger().latest().map(|snapshot| {
                let values = valuation::value_snapshot(
                    snapshot,
                    &book,
                    display,
                    valuation::Basis::SnapshotDate,
                );
                (snapshot.date(), values.liabilities())
            })
        };

        let summary = v_flex()
            .id("liabilities-summary")
            .test_support()
            .gap_1()
            .child(
                h_flex()
                    .gap_6()
                    .items_baseline()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_baseline()
                            .child(ui::caption(t!("liabilities.total"), cx))
                            .child(ui::number(ui::money(total, display, hidden)).text_xl()),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_baseline()
                            .child(ui::caption(t!("liabilities.due_this_month"), cx))
                            .child(ui::number(ui::money(month_due, display, hidden)).text_xl()),
                    )
                    .when_some(next, |row, next| {
                        row.child(
                            h_flex()
                                .gap_2()
                                .items_baseline()
                                .child(ui::caption(t!("liabilities.next"), cx))
                                .child(div().text_sm().child(format!(
                                    "{} {} {}",
                                    next.due.date.format("%m-%d"),
                                    next.name,
                                    next.due.amount.map_or("—".to_owned(), |a| ui::money(
                                        a,
                                        next.due.currency,
                                        hidden
                                    ))
                                ))),
                        )
                    }),
            )
            .when_some(ledger_note, |column, (date, ledger_total)| {
                let differs = total > Decimal::ZERO
                    && ((ledger_total - total).abs() / total) > Decimal::new(1, 2);
                column.child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(ui::caption(
                            t!(
                                "liabilities.ledger_total",
                                date = date.format("%m-%d"),
                                amount = ui::money(ledger_total, display, hidden)
                            ),
                            cx,
                        ))
                        .when(differs, |row| {
                            row.child(ui::info_tip(
                                "liabilities-ledger-tip",
                                t!("liabilities.ledger_tip"),
                            ))
                        }),
                )
            });

        // 日历
        let shown = if self.tools.liabilities_filter.calendar_all {
            calendar.len()
        } else {
            CALENDAR_ROWS.min(calendar.len())
        };
        let hidden_rows = calendar.len() - shown;
        let calendar_view = (!calendar.is_empty()).then(|| {
            v_flex()
                .id("liabilities-calendar")
                .test_support()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(t!("liabilities.next_30_days")),
                )
                .children(calendar.iter().take(shown).enumerate().map(|(index, row)| {
                    let overdue = row.due.overdue(today);
                    let kind = match row.due.kind {
                        DueKind::Card => t!("liabilities.due"),
                        DueKind::Rent => t!("liability.rent"),
                        DueKind::Loan => t!("liabilities.monthly_payment_short"),
                    };
                    let status = if overdue {
                        days_text(row.due.date, today)
                    } else if row.due.auto {
                        t!("liabilities.auto_debit").into_owned()
                    } else {
                        days_text(row.due.date, today)
                    };
                    let (id, date) = (row.id, row.due.date);
                    let actionable = row.due.markable;
                    h_flex()
                        .id(SharedString::from(format!("calendar-row-{index}")))
                        .gap_3()
                        .px_2()
                        .py_1()
                        .items_center()
                        .child(div().w(px(20.)).text_color(danger).child(if overdue {
                            "⚠"
                        } else {
                            ""
                        }))
                        .child(
                            div()
                                .w(px(56.))
                                .text_sm()
                                .child(row.due.date.format("%m-%d").to_string()),
                        )
                        .child(div().flex_1().text_sm().child(row.name.clone()))
                        .child(div().w(px(56.)).text_xs().text_color(muted).child(kind))
                        .child(div().w(px(120.)).child(ui::number(
                            row.due.amount.map_or("—".to_owned(), |a| {
                                ui::money(a, row.due.currency, hidden)
                            }),
                        )))
                        .child(
                            div()
                                .w(px(96.))
                                .text_sm()
                                .text_color(if overdue { danger } else { muted })
                                .child(status),
                        )
                        .child(div().w(px(88.)).children(actionable.then(|| {
                            Button::new(SharedString::from(format!("calendar-pay-{index}")))
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .outline()
                                .label(if row.due.kind == DueKind::Card {
                                    t!("liabilities.mark_paid")
                                } else {
                                    t!("liabilities.mark_paid_rent")
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.mark_settled(id, date, window, cx)
                                }))
                        })))
                }))
                .when(hidden_rows > 0, |column| {
                    column.child(
                        Button::new("calendar-more")
                            .ghost()
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("liabilities.more", count = hidden_rows))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tools.liabilities_filter.calendar_all = true;
                                cx.notify();
                            })),
                    )
                })
        });

        // 三类分区
        let expanded = self
            .tools
            .expanded
            .filter(|(page, _)| *page == Destination::Liabilities)
            .map(|(_, id)| id);
        let cards: Vec<&Stored<Liability>> = data
            .liabilities
            .iter()
            .filter(|s| matches!(s.value, Liability::CreditCard(_)))
            .collect();
        let rents: Vec<&Stored<Liability>> = data
            .liabilities
            .iter()
            .filter(|s| matches!(s.value, Liability::Rent(_)))
            .collect();
        let loans: Vec<&Stored<Liability>> = data
            .liabilities
            .iter()
            .filter(|s| matches!(s.value, Liability::Loan(_)))
            .collect();

        let card_section = (!cards.is_empty()).then(|| {
            let best = cards
                .iter()
                .filter_map(|s| match &s.value {
                    Liability::CreditCard(c) => Some((c, c.grace_days(today))),
                    _ => None,
                })
                .max_by_key(|(_, days)| *days);
            let tiles: Vec<AnyElement> = cards
                .iter()
                .map(|s| self.card_tile(s, expanded == Some(s.id), display, hidden, today, cx))
                .collect();
            let detail = expanded
                .and_then(|id| cards.iter().find(|s| s.id == id))
                .map(|s| self.card_detail(s, hidden, today, cx));
            v_flex()
                .id("liabilities-cards")
                .test_support()
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .child(t!("liability.credit_card")),
                        )
                        .when_some(best, |row, (card, days)| {
                            row.child(ui::caption(
                                t!("liabilities.best_card", name = card.name, days = days),
                                cx,
                            ))
                        }),
                )
                .child(h_flex().gap_3().flex_wrap().items_start().children(tiles))
                .children(detail)
        });
        let rent_section = (!rents.is_empty()).then(|| {
            let rows: Vec<AnyElement> = rents
                .iter()
                .map(|s| self.rent_row(s, expanded == Some(s.id), display, hidden, today, cx))
                .collect();
            v_flex()
                .id("liabilities-rents")
                .test_support()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(t!("liability.rent")),
                )
                .children(rows)
        });
        let loan_section = (!loans.is_empty()).then(|| {
            let mut groups: BTreeMap<String, Vec<&Stored<Liability>>> = BTreeMap::new();
            for s in &loans {
                let key = match &s.value {
                    Liability::Loan(l) => l.group.clone().unwrap_or_else(|| format!("#{}", s.id)),
                    _ => String::new(),
                };
                groups.entry(key).or_default().push(s);
            }
            let rows: Vec<AnyElement> = groups
                .values()
                .map(|members| self.loan_row(members, expanded, display, hidden, today, cx))
                .collect();
            v_flex()
                .id("liabilities-loans")
                .test_support()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(t!("liabilities.loans")),
                )
                .children(rows)
        });

        let body = v_flex()
            .gap_5()
            .pb_6()
            .children(unreadable_notice(unreadable, cx))
            .child(summary)
            .child(cash_flow)
            .children(calendar_view)
            .children(card_section)
            .children(rent_section)
            .children(loan_section);
        page("liabilities-page", header, body)
    }

    fn cash_flow_calendar(
        &self,
        data: &tools::Collection,
        today: NaiveDate,
        display: Fiat,
        hidden: bool,
        convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filter = &self.tools.liabilities_filter;
        let toggle = Button::new("cash-flow-calendar")
            .ghost()
            .icon(if filter.cash_flow_open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .label(t!("cash_flow.title"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.tools.liabilities_filter.cash_flow_open ^= true;
                cx.notify();
            }));
        let mut section =
            ui::card(cx).child(h_flex().justify_between().child(toggle).child(ui::info_tip(
                "cash-flow-assumptions",
                t!("cash_flow.assumptions").into_owned(),
            )));
        if !filter.cash_flow_open {
            return section.into_any_element();
        }

        let mut cash = BTreeMap::<String, Vec<_>>::new();
        let snapshot = self.ledger.read(cx).ledger().latest();
        if let Some(snapshot) = snapshot {
            for position in snapshot.positions() {
                if let ledger::Holding::Fiat(balance) = position.holding()
                    && balance.amount() > Decimal::ZERO
                {
                    cash.entry(position.account().to_owned())
                        .or_default()
                        .push((balance.amount(), balance.currency()));
                }
            }
        }
        let mut opening = Decimal::ZERO;
        let mut missing = 0;
        let mut selected = 0;
        let mut accounts = h_flex().gap_2().flex_wrap();
        for (account, balances) in cash {
            let included = !filter.cash_flow_excluded.contains(&account);
            if included {
                selected += 1;
                for (amount, currency) in balances {
                    if let Some(value) = convert(amount, currency) {
                        opening += value;
                    } else {
                        missing += 1;
                    }
                }
            }
            accounts = accounts.child(
                gpui_kit::component::checkbox::Checkbox::new(SharedString::from(format!(
                    "cash-account:{account}"
                )))
                .label(account.clone())
                .checked(included)
                .on_click(cx.listener(move |this, checked, _, cx| {
                    let excluded = &mut this.tools.liabilities_filter.cash_flow_excluded;
                    if *checked {
                        excluded.remove(&account);
                    } else {
                        excluded.insert(account.clone());
                    }
                    cx.notify();
                })),
            );
        }

        let terms = if filter.cash_flow_terms {
            self.term_dues(cx)
        } else {
            Vec::new()
        };
        let movements = tools::cash_movements(data, &terms, today);
        let mut days = BTreeMap::<NaiveDate, Vec<_>>::new();
        for movement in movements {
            days.entry(movement.date()).or_default().push(movement);
        }
        let no_movements = days.is_empty();
        let mut balance = opening;
        let mut lowest = (today, opening);
        let mut daily_net = [Decimal::ZERO; 90];
        let mut weekly_counts = [0usize; 13];
        let mut agenda = v_flex()
            .id("cash-flow-agenda")
            .test_support()
            .w_full()
            .gap_3();
        for (date, movements) in days {
            weekly_counts[(date - today).num_days() as usize / 7] += movements.len();
            let mut entries = v_flex().gap_1();
            for movement in movements {
                let amount = movement.amount();
                if let Some(value) = amount.and_then(|amount| convert(amount, movement.currency()))
                {
                    balance += value;
                    daily_net[(date - today).num_days() as usize] += value;
                } else {
                    missing += 1;
                }
                entries = entries.child(
                    h_flex()
                        .text_sm()
                        .gap_3()
                        .justify_between()
                        .child(div().child(movement.name().to_owned()))
                        .child(ui::number(amount.map_or_else(
                            || t!("cash_flow.unknown").into_owned(),
                            |amount| ui::money(amount, movement.currency(), hidden),
                        ))),
                );
            }
            if balance < lowest.1 || date == today {
                lowest = (date, balance);
            }
            agenda = agenda.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_3()
                            .child(div().child(date.to_string()))
                            .when(selected > 0, |row| {
                                row.child(div().child(t!(
                                    "cash_flow.balance",
                                    amount = ui::money(balance, display, hidden)
                                )))
                            }),
                    )
                    .child(entries),
            );
        }
        let controls = v_flex()
            .gap_2()
            .child(ui::caption(t!("cash_flow.accounts"), cx))
            .child(accounts)
            .child(
                gpui_kit::component::checkbox::Checkbox::new("cash-flow-terms")
                    .label(t!("cash_flow.terms").into_owned())
                    .checked(filter.cash_flow_terms)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.tools.liabilities_filter.cash_flow_terms = *checked;
                        cx.notify();
                    })),
            );
        if missing > 0 {
            section = section.child(ui::caption(t!("cash_flow.partial", count = missing), cx));
        }
        if let Some(snapshot) = snapshot.filter(|_| selected > 0) {
            let end = today + chrono::Duration::days(89);
            let metric = |label, value, date: NaiveDate| {
                v_flex()
                    .flex_1()
                    .gap_1()
                    .child(ui::caption(label, cx))
                    .child(
                        ui::number(ui::money(value, display, hidden))
                            .text_left()
                            .text_xl(),
                    )
                    .child(ui::caption(date.to_string(), cx))
            };
            section = section.child(ui::stat_grid(
                3,
                [
                    metric(t!("cash_flow.start_label"), opening, snapshot.date()),
                    metric(t!("cash_flow.low_label"), lowest.1, lowest.0),
                    metric(t!("cash_flow.end_label"), balance, end),
                ],
            ));
            if !hidden {
                let mut running = opening;
                let series: Vec<_> = daily_net
                    .iter()
                    .enumerate()
                    .map(|(index, change)| {
                        running += change;
                        (today + chrono::Duration::days(index as i64), running)
                    })
                    .collect();
                let scale = crate::format::NiceScale::new(
                    series
                        .iter()
                        .map(|p| p.1)
                        .min()
                        .unwrap_or(opening)
                        .to_f64()
                        .unwrap_or_default(),
                    series
                        .iter()
                        .map(|p| p.1)
                        .max()
                        .unwrap_or(opening)
                        .to_f64()
                        .unwrap_or_default(),
                    4,
                );
                let color = cx.theme().chart_1;
                section = section
                    .child(ui::caption(
                        t!("cash_flow.trend", currency = display.code()),
                        cx,
                    ))
                    .child(
                        div()
                            .id("cash-flow-balance-plot")
                            .test_support()
                            .w_full()
                            .h(px(190.))
                            .child(
                                AreaChart::new(series)
                                    .id("cash-flow-balance-area")
                                    .name(t!("cash_flow.low_series"))
                                    .accessibility_label(t!(
                                        "cash_flow.trend",
                                        currency = display.code()
                                    ))
                                    .x(|p| p.0.format("%m/%d").to_string())
                                    .y(|p| p.1.to_f64().unwrap_or_default())
                                    .tooltip_title(|p| p.0.to_string().into())
                                    .tooltip_value(move |p, _, _| {
                                        ui::money(p.1, display, false).into()
                                    })
                                    .stroke(color)
                                    .fill(color.opacity(0.12))
                                    .step_after()
                                    .point_count(90)
                                    .y_axis(true)
                                    .y_domain(scale.low, scale.high)
                                    .y_tick_count(4)
                                    .x_tick_count(5)
                                    .grid(true)
                                    .grid_dashed(true)
                                    .appear(false),
                            ),
                    );
            }
        } else {
            section = section.child(ui::caption(t!("cash_flow.no_cash"), cx));
        }
        if !hidden && daily_net.iter().any(|value| !value.is_zero()) {
            let weeks: Vec<_> = daily_net
                .chunks(7)
                .enumerate()
                .map(|(index, days)| {
                    let start = today + chrono::Duration::days((index * 7) as i64);
                    (
                        start,
                        start + chrono::Duration::days(days.len() as i64 - 1),
                        days.iter().sum::<Decimal>(),
                    )
                })
                .collect();
            let (positive, negative) = crate::format::rise_fall(cx);
            section = section
                .child(ui::caption(
                    t!("cash_flow.weekly", currency = display.code()),
                    cx,
                ))
                .child(
                    div().w_full().h(px(120.)).child(
                        BarChart::new(weeks)
                            .id("cash-flow-weekly-bars")
                            .accessibility_label(t!("cash_flow.weekly", currency = display.code()))
                            .band(|p| p.0.format("%m/%d").to_string())
                            .value(|p| p.2.to_f64().unwrap_or_default())
                            .fill(move |p, _, _, _| {
                                if p.2.is_sign_negative() {
                                    negative
                                } else {
                                    positive
                                }
                            })
                            .tooltip_title(|p| format!("{} – {}", p.0, p.1).into())
                            .tooltip_value(move |p, _| ui::money(p.2, display, false).into())
                            .band_count(13)
                            .band_tick_count(5)
                            .value_axis(true)
                            .value_tick_count(3)
                            .max_band_width(px(26.))
                            .grid(true)
                            .appear(false),
                    ),
                );
        }
        if hidden && !no_movements {
            let counts = weekly_counts
                .into_iter()
                .enumerate()
                .map(|(index, count)| (today + chrono::Duration::weeks(index as i64), count))
                .collect::<Vec<_>>();
            let color = cx.theme().chart_1;
            section = section
                .child(ui::caption(t!("cash_flow.counts"), cx))
                .child(
                    div()
                        .id("cash-flow-count-plot")
                        .test_support()
                        .w_full()
                        .h(px(120.))
                        .child(
                            BarChart::new(counts)
                                .id("cash-flow-week-counts")
                                .accessibility_label(t!("cash_flow.counts"))
                                .name(t!("cash_flow.counts"))
                                .band(|p| p.0.format("%m/%d").to_string())
                                .value(|p| p.1 as f64)
                                .fill(move |_, _, _, _| color)
                                .band_count(13)
                                .band_tick_count(5)
                                .max_band_width(px(26.))
                                .appear(false),
                        ),
                );
        }
        section = section
            .child(controls)
            .child(ui::caption(t!("cash_flow.agenda"), cx));
        if no_movements {
            section = section.child(ui::caption(t!("cash_flow.empty"), cx));
        }
        section.child(agenda).into_any_element()
    }

    fn card_tile(
        &self,
        stored: &Stored<Liability>,
        expanded: bool,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Liability::CreditCard(card) = &stored.value else {
            return div().into_any_element();
        };
        let _ = display;
        let id = stored.id;
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let state = card.state(today);
        let (status, bad) = card_status_text(card, today);
        let utilisation = (card.utilisation(today) * Decimal::ONE_HUNDRED).round_dp(1);
        let bar = utilisation.to_f32().unwrap_or_default().min(100.);
        v_flex()
            .id(SharedString::from(format!("card-{id}")))
            .test_support()
            .w(px(260.))
            .gap_2()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(if expanded {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .bg(cx.theme().secondary)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tools.expanded = if expanded {
                    None
                } else {
                    Some((Destination::Liabilities, id))
                };
                cx.notify();
            }))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(format!(
                                "{}{}",
                                card.name,
                                card.last4
                                    .as_ref()
                                    .map_or(String::new(), |l| format!("  ··{l}"))
                            )),
                    )
                    .child(self.liability_menu(stored, Kind::Card, cx)),
            )
            .child(match state.status {
                CardStatus::Due | CardStatus::Overdue => div()
                    .text_sm()
                    .text_color(if bad { danger } else { cx.theme().foreground })
                    .child(t!(
                        "liabilities.owed",
                        amount = ui::money(state.owed, card.currency, hidden)
                    )),
                _ => div().text_sm().text_color(muted).child(status.clone()),
            })
            .child(div().text_xs().text_color(muted).child(
                if matches!(state.status, CardStatus::Due | CardStatus::Overdue) {
                    t!(
                        "liabilities.due_on_days",
                        date = state.due.format("%m-%d"),
                        days = days_text(state.due, today)
                    )
                } else {
                    t!("liabilities.due_on", date = state.due.format("%m-%d"))
                },
            ))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("field.limit_label")),
                    )
                    .child(div().flex_1().child(
                        Progress::new(SharedString::from(format!("card-util-{id}"))).value(bar),
                    ))
                    .child(ui::number(format!("{utilisation}%")).text_xs()),
            )
            .into_any_element()
    }

    fn card_detail(
        &self,
        stored: &Stored<Liability>,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Liability::CreditCard(card) = &stored.value else {
            return div().into_any_element();
        };
        let id = stored.id;
        let muted = cx.theme().muted_foreground;
        let mut bills = card.bills.clone();
        bills.sort_by_key(|b| std::cmp::Reverse(b.statement));
        let state = card.state(today);
        let needs_bill = state.status == CardStatus::NeedsBill;
        v_flex()
            .id(SharedString::from(format!("card-detail-{id}")))
            .test_support()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(cx.theme().secondary)
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(t!("savings.detail", name = card.name)),
            )
            .child(div().text_sm().text_color(muted).child(t!(
                "liabilities.card_detail",
                limit = ui::money(card.limit, card.currency, hidden),
                usage = (card.utilisation(today) * Decimal::ONE_HUNDRED).round_dp(1),
                deadline = card.swipe_deadline(today).format("%m-%d"),
                days = card.grace_days(today)
            )))
            .child(
                v_flex()
                    .gap_1()
                    .child(ui::caption(t!("liabilities.recent_bills"), cx))
                    .children(bills.iter().take(6).map(|bill| {
                        let status = if bill.paid.is_some() || card.is_settled(bill, today) {
                            t!("liabilities.paid")
                        } else if card.due_of(bill.statement) < today {
                            t!("liabilities.overdue")
                        } else {
                            t!("liabilities.due")
                        };
                        h_flex()
                            .gap_4()
                            .text_sm()
                            .child(div().w(px(96.)).child(bill.statement.to_string()))
                            .child(div().w(px(120.)).child(match bill.amount {
                                Some(amount) => {
                                    ui::number(ui::money(amount, card.currency, hidden))
                                }
                                None => ui::caption(t!("liabilities.no_amount"), cx),
                            }))
                            .child(div().w(px(120.)).text_color(muted).child(t!(
                                "liabilities.due_on",
                                date = card.due_of(bill.statement).format("%m-%d")
                            )))
                            .child(status)
                    }))
                    .when(bills.is_empty(), |c| {
                        c.child(ui::caption(t!("liabilities.no_bills"), cx))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child({
                        let button = Button::new(SharedString::from(format!("card-bill-{id}")))
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("liabilities.fill_bill"));
                        let button = if needs_bill {
                            button.primary()
                        } else {
                            button.outline()
                        };
                        let target = stored.clone();
                        button.on_click(cx.listener(move |this, _, window, cx| {
                            this.open_bill_form(target.clone(), window, cx)
                        }))
                    })
                    .when_some(card.payable_statement(today), |row, statement| {
                        let due = card.due_of(statement);
                        row.child(
                            Button::new(SharedString::from(format!("card-pay-{id}")))
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .outline()
                                .label(t!("liabilities.mark_paid"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.mark_settled(id, due, window, cx)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn rent_row(
        &self,
        stored: &Stored<Liability>,
        expanded: bool,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Liability::Rent(rent) = &stored.value else {
            return div().into_any_element();
        };
        let _ = display;
        let id = stored.id;
        let (muted, warning, danger) = (
            cx.theme().muted_foreground,
            cx.theme().warning,
            cx.theme().danger,
        );
        let overdue = rent.overdue_period(today).map(|i| rent.pay_date(i));
        let next = overdue.or_else(|| rent.next_payment(today));
        let lease_soon = rent
            .lease_end
            .is_some_and(|end| end >= today && (end - today).num_days() <= 30);
        let detail = expanded.then(|| {
            let mut payments = rent.payments.clone();
            payments.sort_by_key(|p| std::cmp::Reverse(p.date));
            v_flex()
                .id(SharedString::from(format!("rent-detail-{id}")))
                .test_support()
                .gap_2()
                .p_4()
                .ml_10()
                .rounded(px(8.))
                .bg(cx.theme().secondary)
                .child(div().text_sm().child({
                    let mut text = t!(
                        "liabilities.rent_monthly",
                        amount = ui::money(rent.per_month(), rent.currency, hidden)
                    )
                    .into_owned();
                    if let Some(deposit) = rent.deposit {
                        text.push_str(&t!(
                            "liabilities.rent_deposit",
                            amount = ui::money(deposit, rent.currency, hidden)
                        ));
                    }
                    text
                }))
                .child(
                    div()
                        .text_sm()
                        .text_color(if lease_soon { warning } else { muted })
                        .child(rent.lease_end.map_or_else(
                            || t!("liabilities.lease_open"),
                            |end| t!("liabilities.lease_until", date = end),
                        )),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(ui::caption(t!("liabilities.payments"), cx))
                        .children(payments.iter().take(6).map(|p| {
                            h_flex()
                                .gap_4()
                                .text_sm()
                                .child(div().w(px(96.)).child(p.date.to_string()))
                                .child(ui::number(p.amount.map_or("—".to_owned(), |amount| {
                                    ui::money(amount, rent.currency, hidden)
                                })))
                        }))
                        .when(payments.is_empty(), |c| {
                            c.child(ui::caption(t!("liabilities.no_payments"), cx))
                        }),
                )
        });
        v_flex()
            .id(SharedString::from(format!("rent-{id}")))
            .test_support()
            .child(
                h_flex()
                    .id(SharedString::from(format!("rent-row-{id}")))
                    .test_support()
                    .gap_3()
                    .px_2()
                    .py_2()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|r| r.bg(cx.theme().secondary))
                    .when(expanded, |r| r.bg(cx.theme().secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.expanded = if expanded {
                            None
                        } else {
                            Some((Destination::Liabilities, id))
                        };
                        cx.notify();
                    }))
                    .child(ui::product_avatar(cx.theme().chart_4))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(rent.name.clone()))
                            .child(div().text_xs().text_color(muted).child({
                                let mut text = t!(
                                    "liabilities.rent_subtitle",
                                    cycle = rent.cycle.label(),
                                    day = rent.pay_day
                                )
                                .into_owned();
                                if let Some(end) = rent.lease_end {
                                    text.push_str(" · ");
                                    text.push_str(&t!("liabilities.lease_until", date = end));
                                }
                                text
                            })),
                    )
                    .child(div().w(px(120.)).child(ui::number(ui::money(
                        rent.amount,
                        rent.currency,
                        hidden,
                    ))))
                    .child(
                        div()
                            .w(px(110.))
                            .text_right()
                            .text_sm()
                            .text_color(if overdue.is_some() { danger } else { muted })
                            .child(next.map_or("—".to_owned(), |d| {
                                if overdue.is_some() {
                                    t!("liabilities.overdue_on", date = d.format("%m-%d"))
                                        .into_owned()
                                } else {
                                    d.format("%m-%d").to_string()
                                }
                            })),
                    )
                    .child(self.liability_menu(stored, Kind::Rent, cx)),
            )
            .children(detail)
            .into_any_element()
    }

    fn loan_row(
        &self,
        members: &[&Stored<Liability>],
        expanded: Option<i64>,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let loans: Vec<(&Stored<Liability>, &Loan)> = members
            .iter()
            .filter_map(|s| match &s.value {
                Liability::Loan(l) => Some((*s, l)),
                _ => None,
            })
            .collect();
        let Some(&(first, head)) = loans.first() else {
            return div().into_any_element();
        };
        let _ = display;
        let id = first.id;
        let muted = cx.theme().muted_foreground;
        let is_open = loans.iter().any(|(s, _)| expanded == Some(s.id));
        let title = head.group.clone().unwrap_or_else(|| head.name.clone());
        let remaining: Decimal = loans
            .iter()
            .map(|(_, l)| l.remaining_principal(today))
            .sum();
        let monthly: Decimal = loans
            .iter()
            .map(|(_, l)| {
                let paid = l.paid_periods(today) as usize;
                l.schedule()
                    .get(paid)
                    .map_or(Decimal::ZERO, |row| row.payment)
            })
            .sum();
        let paid = head.paid_periods(today);
        let kinds = loans
            .iter()
            .map(|(_, l)| l.kind.label())
            .collect::<Vec<_>>();
        let subtitle = t!(
            "liabilities.loan_subtitle",
            kind = kinds.first().map_or("", |kind| kind.as_ref()),
            method = head.method.label(),
            period = (paid + 1).min(head.months),
            months = head.months
        )
        .into_owned();
        let detail = is_open.then(|| {
            let parts = loans.iter().map(|(s, loan)| {
                let schedule = loan.schedule();
                let paid = loan.paid_periods(today);
                let paid_interest: Decimal = schedule
                    .iter()
                    .take(paid as usize)
                    .map(|r| r.interest)
                    .sum();
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(loan.name.clone()),
                    )
                    .child(div().text_sm().text_color(muted).child(t!(
                        "liabilities.loan_detail",
                        payment = ui::money(loan.first_payment_amount(), loan.currency, hidden),
                        principal =
                            ui::money(loan.remaining_principal(today), loan.currency, hidden),
                        interest = ui::money(paid_interest, loan.currency, hidden),
                        left = loan.months - paid.min(loan.months),
                        maturity = loan.maturity()
                    )))
                    .child(
                        div()
                            .id(SharedString::from(format!("loan-schedule-{}", s.id)))
                            .h(px(220.))
                            .overflow_y_scroll()
                            .child(v_flex().children(schedule.iter().map(|row| {
                                let done = row.date <= today;
                                h_flex()
                                    .gap_3()
                                    .text_xs()
                                    .py_px()
                                    .text_color(if done { muted } else { cx.theme().foreground })
                                    .when(row.index == paid + 1, |r| r.bg(cx.theme().accent))
                                    .child(div().w(px(36.)).child(row.index.to_string()))
                                    .child(div().w(px(80.)).child(row.date.to_string()))
                                    .child(div().w(px(100.)).child(ui::number(ui::money(
                                        row.payment,
                                        loan.currency,
                                        hidden,
                                    ))))
                                    .child(div().w(px(100.)).child(ui::number(ui::money(
                                        row.principal,
                                        loan.currency,
                                        hidden,
                                    ))))
                                    .child(div().w(px(100.)).child(ui::number(ui::money(
                                        row.interest,
                                        loan.currency,
                                        hidden,
                                    ))))
                                    .child(div().w(px(120.)).child(ui::number(ui::money(
                                        row.balance,
                                        loan.currency,
                                        hidden,
                                    ))))
                            }))),
                    )
                    .child(h_flex().gap_2().child({
                        let (target, kind) = ((*s).clone(), Kind::Loan);
                        Button::new(SharedString::from(format!("loan-edit-{}", s.id)))
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .outline()
                            .label(t!("common.edit"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_liability_form(kind, Some(target.clone()), window, cx)
                            }))
                    }))
            });
            v_flex()
                .id(SharedString::from(format!("loan-detail-{id}")))
                .test_support()
                .gap_3()
                .p_4()
                .ml_10()
                .rounded(px(8.))
                .bg(cx.theme().secondary)
                .children(parts.collect::<Vec<_>>())
                .child(ui::caption(t!("liabilities.unsupported"), cx))
        });
        v_flex()
            .id(SharedString::from(format!("loan-{id}")))
            .test_support()
            .child(
                h_flex()
                    .id(SharedString::from(format!("loan-row-{id}")))
                    .test_support()
                    .gap_3()
                    .px_2()
                    .py_2()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|r| r.bg(cx.theme().secondary))
                    .when(is_open, |r| r.bg(cx.theme().secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.expanded = if is_open {
                            None
                        } else {
                            Some((Destination::Liabilities, id))
                        };
                        cx.notify();
                    }))
                    .child(ui::product_avatar(cx.theme().chart_5))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(title))
                            .child(div().text_xs().text_color(muted).child(subtitle)),
                    )
                    .child(
                        v_flex()
                            .items_end()
                            .w(px(160.))
                            .child(ui::number(
                                t!(
                                    "liabilities.remaining",
                                    amount = ui::money(remaining, head.currency, hidden)
                                )
                                .into_owned(),
                            ))
                            .child(ui::caption(
                                t!(
                                    "liabilities.monthly_payment",
                                    amount = ui::money(monthly, head.currency, hidden)
                                ),
                                cx,
                            )),
                    )
                    .child(self.liability_menu(first, Kind::Loan, cx)),
            )
            .children(detail)
            .into_any_element()
    }
}
