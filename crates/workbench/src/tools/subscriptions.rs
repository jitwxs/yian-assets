//! 订阅：月度总览、即将扣费、列表。

use rust_i18n::t;
use std::collections::BTreeMap;
use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::component::{
    ActiveTheme as _, IconName,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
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
use tools::{Collection, Cycle, Liability, Platform, Stored, Subscription, SubscriptionState};

use super::common::{
    Field, Form, FormSpec, MenuAction, confirm_delete, decimal_text, empty_state, open_form,
    optional_text, page, page_header, parse_date, parse_decimal, parse_optional_date, report,
    row_menu, unreadable_notice,
};
use super::{converter, today};
use crate::navigation::Destination;
use crate::shell::Shell;
use crate::tools_model::ToolsModel;
use crate::ui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sort {
    #[default]
    Next,
    Amount,
}

#[derive(Default)]
pub(crate) struct View {
    pub ended: bool,
    pub sort: Sort,
}

fn state_text(subscription: &Subscription, today: NaiveDate) -> String {
    match subscription.state(today) {
        SubscriptionState::Renewing => subscription
            .next_charge(today)
            .map_or_else(String::new, |date| {
                t!("subscriptions.renews_on", date = date.format("%m-%d")).into_owned()
            }),
        SubscriptionState::Ending(date) => {
            t!("subscription.state.ending", date = date.format("%m-%d")).into_owned()
        }
        SubscriptionState::Ended => t!("subscription.state.ended").into_owned(),
    }
}

fn subtitle(subscription: &Subscription, today: NaiveDate) -> String {
    let renew = match subscription.state(today) {
        SubscriptionState::Renewing => t!("subscription.state.renewing").into_owned(),
        SubscriptionState::Ending(date) => {
            t!("subscriptions.until", date = date.format("%m-%d")).into_owned()
        }
        SubscriptionState::Ended => t!("subscription.state.ended").into_owned(),
    };
    format!(
        "{} · {} · {renew}",
        subscription.platform.label(),
        subscription.cycle.label()
    )
}

fn cards(data: &Collection) -> Vec<(i64, String)> {
    data.liabilities
        .iter()
        .filter_map(|stored| match &stored.value {
            Liability::CreditCard(card) => Some((stored.id, card.name.clone())),
            _ => None,
        })
        .collect()
}

fn subscription_fields(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    existing: Option<&Subscription>,
    cards: &[(i64, String)],
    hidden: bool,
) -> Vec<Field> {
    let today = today();
    let name = existing.map_or_else(String::new, |s| s.name.clone());
    let (platform, other) = match existing.map(|s| &s.platform) {
        Some(Platform::Other(name)) => (Platform::PRESETS.len(), name.clone()),
        Some(platform) => (
            Platform::PRESETS
                .iter()
                .position(|p| p == platform)
                .unwrap_or(0),
            String::new(),
        ),
        None => (0, String::new()),
    };
    let amount = existing.map_or_else(String::new, |s| decimal_text(s.amount));
    let currency = existing
        .and_then(|s| Fiat::ALL.iter().position(|f| *f == s.currency))
        .unwrap_or(0);
    let cycle = existing.map_or(0, |s| usize::from(s.cycle == Cycle::Yearly));
    let first = existing.map_or(today, |s| s.first_charge);
    let renew = existing.is_none_or(|s| s.auto_renew);
    let ended = existing
        .and_then(|s| s.ended)
        .map(|d| d.to_string())
        .unwrap_or_default();
    let payment = existing
        .and_then(|s| s.payment)
        .and_then(|id| cards.iter().position(|(card, _)| *card == id))
        .map_or(0, |index| index + 1);
    let note = existing.and_then(|s| s.note.clone()).unwrap_or_default();

    let mut platforms: Vec<String> = Platform::PRESETS
        .iter()
        .map(|p| p.label().into_owned())
        .collect();
    platforms.push(t!("subscriptions.platform.other").into_owned());
    let mut payments = vec![t!("subscriptions.payment.none").into_owned()];
    payments.extend(cards.iter().map(|(_, name)| name.clone()));

    let mut fields = vec![
        Field::text(
            window,
            cx,
            "name",
            t!("assets.column.name"),
            name,
            t!("subscriptions.name_placeholder"),
        ),
        Field::choice("platform", t!("pdf.column.platform"), platforms, platform),
        Field::text(
            window,
            cx,
            "platform_other",
            t!("subscriptions.platform_name"),
            other,
            t!("subscriptions.platform_name"),
        )
        .show_if("platform", Platform::PRESETS.len()),
        Field::money(
            window,
            cx,
            "amount",
            t!("tools.period_amount"),
            amount,
            hidden,
        )
        .half(),
        Field::choice(
            "currency",
            t!("tools.currency"),
            Fiat::ALL.map(|f| f.code()),
            currency,
        )
        .half(),
        Field::choice(
            "cycle",
            t!("subscriptions.cycle"),
            Cycle::ALL.map(|cycle| cycle.label()),
            cycle,
        ),
        Field::date(
            window,
            cx,
            "first",
            t!("subscriptions.first_charge"),
            first.to_string(),
        ),
        Field::switch("renew", t!("subscription.state.renewing"), renew),
        Field::date(window, cx, "ended", t!("subscriptions.end_date"), ended)
            .hint(t!("subscriptions.end_hint")),
    ];
    if !cards.is_empty() {
        fields.push(Field::choice(
            "payment",
            t!("subscriptions.card"),
            payments,
            payment,
        ));
    }
    fields.push(Field::text(
        window,
        cx,
        "note",
        t!("pdf.column.note"),
        note,
        t!("tools.optional"),
    ));
    fields
}

fn subscription_from_form(
    form: &Form,
    cx: &gpui_kit::App,
    base: Option<&Subscription>,
    cards: &[(i64, String)],
) -> Result<Subscription, String> {
    let platform = form.choice("platform");
    let renew = form.on("renew");
    let ended = parse_optional_date(&form.text("ended", cx), &t!("subscriptions.end_date"))?;
    let subscription = Subscription {
        name: form.text("name", cx),
        platform: if platform < Platform::PRESETS.len() {
            Platform::PRESETS[platform].clone()
        } else {
            Platform::Other(form.text("platform_other", cx))
        },
        amount: parse_decimal(&form.text("amount", cx), &t!("tools.period_amount"))?,
        currency: Fiat::ALL[form.choice("currency")],
        cycle: Cycle::ALL[form.choice("cycle")],
        first_charge: parse_date(&form.text("first", cx), &t!("subscriptions.first_charge"))?,
        auto_renew: renew,
        ended: if renew { None } else { ended },
        payment: if cards.is_empty() {
            base.and_then(|b| b.payment)
        } else {
            form.choice("payment")
                .checked_sub(1)
                .and_then(|index| cards.get(index))
                .map(|(id, _)| *id)
        },
        note: optional_text(form.text("note", cx)),
    };
    subscription.validate()?;
    Ok(subscription)
}

impl Shell {
    pub(crate) fn open_subscription_form(
        &self,
        existing: Option<Stored<Subscription>>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let data = ToolsModel::global(cx).read(cx).snapshot();
        let cards = cards(&data);
        let hidden = self.preferences.read(cx).amounts_hidden();
        let fields = subscription_fields(
            window,
            cx,
            existing.as_ref().map(|s| &s.value),
            &cards,
            hidden,
        );
        let id = existing.as_ref().map(|s| s.id);
        let base = existing.map(|s| s.value);
        open_form(
            FormSpec {
                id: "subscription",
                title: if id.is_some() {
                    t!("subscriptions.edit")
                } else {
                    t!("subscriptions.new")
                }
                .into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let subscription = subscription_from_form(form, cx, base.as_ref(), &cards)?;
                    ToolsModel::global(cx).update(cx, |model, cx| match id {
                        Some(id) => model.edit_subscription(
                            id,
                            |current| {
                                *current = subscription;
                                Ok(())
                            },
                            cx,
                        ),
                        None => model.add_subscription(subscription, cx).map(|_| ()),
                    })
                }),
                preview: None,
                dialog: false,
            },
            window,
            cx,
        );
    }

    fn open_end_subscription(
        &self,
        stored: Stored<Subscription>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let id = stored.id;
        let first = stored.value.first_charge;
        let fields = vec![Field::date(
            window,
            cx,
            "date",
            t!("subscriptions.ended_on"),
            today().to_string(),
        )];
        open_form(
            FormSpec {
                id: "subscription-end",
                title: t!("subscriptions.end_title", name = stored.value.name).into_owned(),
                submit_label: t!("subscriptions.end").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let date = parse_date(&form.text("date", cx), &t!("subscriptions.ended_on"))?;
                    if date < first {
                        return Err(t!("subscriptions.end_before_first").into_owned());
                    }
                    ToolsModel::global(cx).update(cx, |model, cx| {
                        model.edit_subscription(
                            id,
                            |current| {
                                current.end_on(date);
                                Ok(())
                            },
                            cx,
                        )
                    })
                }),
                preview: None,
                dialog: true,
            },
            window,
            cx,
        );
    }

    pub(crate) fn subscriptions_page(&self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tools = ToolsModel::global(cx);
        let data = tools.read(cx).snapshot();
        let unreadable = tools.read(cx).unreadable();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let display = self.preferences.read(cx).currency().fiat();
        let book = self.market.read(cx).book().clone();
        let today = today();
        let muted = cx.theme().muted_foreground;
        let warning = cx.theme().warning;
        let view = &self.tools.subscriptions_view;

        let add = Button::new("subscription-new")
            .primary()
            .icon(IconName::Plus)
            .label(t!("subscriptions.new"))
            .on_click(
                cx.listener(|this, _, window, cx| this.open_subscription_form(None, window, cx)),
            );
        let header = page_header(t!("nav.subscriptions"), None, add, cx);
        if data.subscriptions.is_empty() {
            let shell = cx.weak_entity();
            let body = empty_state(
                "subscriptions-empty",
                t!("subscriptions.empty.title"),
                t!("subscriptions.empty.description"),
                t!("subscriptions.new"),
                move |window, cx| {
                    shell
                        .update(cx, |this, cx| this.open_subscription_form(None, window, cx))
                        .ok();
                },
                cx,
            );
            return page("subscriptions-page", header, body);
        }

        let convert = converter(&book, today, display);
        let monthly = |s: &Subscription| convert(s.per_month(), s.currency);
        let effective: Vec<&Stored<Subscription>> = data
            .subscriptions
            .iter()
            .filter(|s| s.value.is_effective(today))
            .collect();
        let month_total: Decimal = effective.iter().filter_map(|s| monthly(&s.value)).sum();
        let unconverted = effective
            .iter()
            .filter(|s| monthly(&s.value).is_none())
            .count();

        // 即将扣费：30 天内的续费与到期。
        let mut upcoming: Vec<(NaiveDate, &Stored<Subscription>, bool)> = Vec::new();
        for stored in &effective {
            match stored.value.state(today) {
                SubscriptionState::Renewing => {
                    if let Some(date) = stored.value.next_charge(today)
                        && (date - today).num_days() <= 30
                    {
                        upcoming.push((date, stored, false));
                    }
                }
                SubscriptionState::Ending(date) => {
                    if (date - today).num_days() <= 30 {
                        upcoming.push((date, stored, true));
                    }
                }
                SubscriptionState::Ended => {}
            }
        }
        upcoming.sort_by_key(|(date, ..)| *date);

        let query = self
            .tools
            .subscriptions_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let mut rows: Vec<&Stored<Subscription>> = data
            .subscriptions
            .iter()
            .filter(|s| s.value.is_effective(today) != view.ended)
            .filter(|s| {
                query.is_empty()
                    || s.value.name.to_lowercase().contains(&query)
                    || s.value.platform.label().to_lowercase().contains(&query)
            })
            .collect();
        match view.sort {
            Sort::Next => rows.sort_by_key(|s| {
                s.value
                    .next_charge(today)
                    .or(match s.value.state(today) {
                        SubscriptionState::Ending(date) => Some(date),
                        _ => None,
                    })
                    .unwrap_or(NaiveDate::MAX)
            }),
            Sort::Amount => {
                rows.sort_by_key(|s| std::cmp::Reverse(monthly(&s.value).unwrap_or_default()))
            }
        }

        // 构成：按平台。
        let mut groups: BTreeMap<String, Decimal> = BTreeMap::new();
        for stored in &effective {
            let key = stored.value.platform.label().into_owned();
            *groups.entry(key).or_default() += monthly(&stored.value).unwrap_or_default();
        }
        let mut groups: Vec<(String, Decimal)> = groups.into_iter().collect();
        groups.sort_by_key(|(_, value)| std::cmp::Reverse(*value));

        let summary = h_flex()
            .id("subscriptions-summary")
            .test_support()
            .gap_6()
            .items_baseline()
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(ui::caption(t!("subscriptions.monthly"), cx))
                    .child(ui::number(ui::money(month_total, display, hidden)).text_xl()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(ui::caption(t!("subscriptions.yearly"), cx))
                    .child(
                        ui::number(ui::money(month_total * Decimal::from(12), display, hidden))
                            .text_xl(),
                    ),
            )
            .child(ui::caption(
                t!("subscriptions.active_count", count = effective.len()),
                cx,
            ))
            .when(unconverted > 0, |row| {
                row.child(ui::caption(
                    t!("subscriptions.unconverted", count = unconverted),
                    cx,
                ))
            });

        let timeline = (!upcoming.is_empty()).then(|| {
            v_flex()
                .id("subscriptions-upcoming")
                .test_support()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(t!("subscriptions.upcoming")),
                )
                .child(h_flex().gap_2().flex_wrap().children(upcoming.iter().map(
                    |(date, stored, ending)| {
                        let amount = ui::money(stored.value.amount, stored.value.currency, hidden);
                        h_flex()
                            .gap_2()
                            .px_3()
                            .py_1()
                            .rounded(px(8.))
                            .bg(cx.theme().secondary)
                            .text_sm()
                            .child(
                                div()
                                    .text_color(muted)
                                    .child(date.format("%m-%d").to_string()),
                            )
                            .child(stored.value.name.clone())
                            .child(if *ending {
                                div().text_color(warning).child(t!("subscriptions.ends"))
                            } else {
                                div().child(amount)
                            })
                    },
                )))
        });

        let controls = h_flex()
            .gap_3()
            .items_center()
            .child(
                ui::range_chips(
                    "subscriptions-state",
                    [
                        ui::Toggle::new("subscriptions-effective")
                            .label(t!("subscriptions.active"))
                            .checked(!view.ended),
                        ui::Toggle::new("subscriptions-ended")
                            .label(t!("subscription.state.ended"))
                            .checked(view.ended),
                    ],
                )
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.tools.subscriptions_view.ended = index == 1;
                        cx.notify();
                    }
                })),
            )
            .child(
                ui::range_chips(
                    "subscriptions-sort",
                    [
                        ui::Toggle::new("subscriptions-sort-next")
                            .label(t!("subscriptions.sort.date"))
                            .checked(view.sort == Sort::Next),
                        ui::Toggle::new("subscriptions-sort-amount")
                            .label(t!("subscriptions.sort.amount"))
                            .checked(view.sort == Sort::Amount),
                    ],
                )
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.tools.subscriptions_view.sort = [Sort::Next, Sort::Amount][index];
                        cx.notify();
                    }
                })),
            )
            .child(
                div()
                    .w(px(220.))
                    .child(Input::new(&self.tools.subscriptions_search)),
            );

        let expanded = self
            .tools
            .expanded
            .filter(|(page, _)| *page == Destination::Subscriptions)
            .map(|(_, id)| id);
        let list: Vec<AnyElement> = rows
            .iter()
            .map(|stored| {
                self.subscription_row(
                    stored,
                    expanded == Some(stored.id),
                    &convert,
                    display,
                    hidden,
                    today,
                    cx,
                )
            })
            .collect();

        let max = groups
            .iter()
            .map(|(_, v)| *v)
            .max()
            .unwrap_or(Decimal::ONE)
            .max(Decimal::ONE);
        let breakdown = v_flex()
            .id("subscriptions-breakdown")
            .test_support()
            .gap_2()
            .pt_2()
            .child(
                h_flex().gap_3().items_center().child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(t!("subscriptions.breakdown")),
                ),
            )
            .children(groups.iter().map(|(name, value)| {
                let percent = (*value / max * Decimal::ONE_HUNDRED)
                    .to_f32()
                    .unwrap_or_default();
                h_flex()
                    .gap_3()
                    .items_center()
                    .text_sm()
                    .child(div().w(px(96.)).child(name.clone()))
                    .child(div().flex_1().child(
                        Progress::new(SharedString::from(format!("sub-bar-{name}"))).value(percent),
                    ))
                    .child(
                        div().w(px(120.)).child(ui::number(
                            t!(
                                "subscriptions.per_month",
                                amount = ui::money(*value, display, hidden)
                            )
                            .into_owned(),
                        )),
                    )
            }));

        let body = v_flex()
            .gap_4()
            .pb_6()
            .children(unreadable_notice(unreadable, cx))
            .child(summary)
            .children(timeline)
            .child(controls)
            .child(v_flex().gap_1().children(list))
            .when(rows.is_empty(), |column| {
                column.child(ui::caption(
                    if view.ended {
                        t!("subscriptions.none_ended")
                    } else {
                        t!("subscriptions.no_match")
                    },
                    cx,
                ))
            })
            .when(!groups.is_empty(), |column| column.child(breakdown));
        page("subscriptions-page", header, body)
    }

    #[allow(clippy::too_many_arguments)]
    fn subscription_row(
        &self,
        stored: &Stored<Subscription>,
        expanded: bool,
        convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subscription = &stored.value;
        let id = stored.id;
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let ending = matches!(subscription.state(today), SubscriptionState::Ending(_));
        let shell = cx.weak_entity();

        let mut actions = vec![{
            let (shell, target) = (shell.clone(), stored.clone());
            MenuAction::new(t!("common.edit"), move |window, cx| {
                let target = target.clone();
                shell
                    .update(cx, |this, cx| {
                        this.open_subscription_form(Some(target), window, cx)
                    })
                    .ok();
            })
        }];
        match subscription.state(today) {
            SubscriptionState::Renewing => actions.push(MenuAction::new(
                t!("subscriptions.stop_renewal"),
                move |_, cx| {
                    ToolsModel::global(cx).update(cx, |model, cx| {
                        model
                            .edit_subscription(
                                id,
                                |current| {
                                    current.close_renewal(super::today());
                                    Ok(())
                                },
                                cx,
                            )
                            .ok();
                    });
                },
            )),
            SubscriptionState::Ending(_) => actions.push(MenuAction::new(
                t!("subscriptions.start_renewal"),
                move |_, cx| {
                    ToolsModel::global(cx).update(cx, |model, cx| {
                        model
                            .edit_subscription(
                                id,
                                |current| {
                                    current.reopen();
                                    Ok(())
                                },
                                cx,
                            )
                            .ok();
                    });
                },
            )),
            SubscriptionState::Ended => {}
        }
        if !matches!(subscription.state(today), SubscriptionState::Ended) {
            let (shell, target) = (shell.clone(), stored.clone());
            actions.push(MenuAction::new(
                t!("subscriptions.end_menu"),
                move |window, cx| {
                    let target = target.clone();
                    shell
                        .update(cx, |this, cx| {
                            this.open_end_subscription(target, window, cx)
                        })
                        .ok();
                },
            ));
        }
        let name = subscription.name.clone();
        actions.push(
            MenuAction::new(t!("common.delete"), move |window, cx| {
                confirm_delete(
                    t!("subscriptions.delete_title", name = name).into_owned(),
                    t!("tools.delete_description"),
                    window,
                    cx,
                    move |window, cx| {
                        let result = ToolsModel::global(cx)
                            .update(cx, |model, cx| model.delete_subscription(id, cx));
                        report(result, window, cx);
                    },
                );
            })
            .danger(),
        );

        let detail = expanded.then(|| {
            let cards = cards(&ToolsModel::global(cx).read(cx).snapshot());
            let card = subscription
                .payment
                .and_then(|id| cards.iter().find(|(card, _)| *card == id))
                .map(|(_, name)| name.clone());
            let stat = |label: std::borrow::Cow<'static, str>, value: String| {
                v_flex()
                    .gap_1()
                    .child(ui::caption(label, cx))
                    .child(ui::number(value).text_left())
            };
            v_flex()
                .id(SharedString::from(format!("subscription-detail-{id}")))
                .test_support()
                .gap_3()
                .p_4()
                .ml_10()
                .rounded(px(8.))
                .bg(cx.theme().secondary)
                .child(
                    h_flex()
                        .gap_6()
                        .flex_wrap()
                        .child(stat(
                            t!("subscriptions.per_period"),
                            ui::money(subscription.amount, subscription.currency, hidden),
                        ))
                        .child(stat(
                            t!("subscriptions.monthly_average"),
                            ui::money(subscription.per_month(), subscription.currency, hidden),
                        ))
                        .child(stat(
                            t!("subscriptions.yearly_total"),
                            ui::money(subscription.per_year(), subscription.currency, hidden),
                        ))
                        .child(stat(
                            t!("subscriptions.first_charge_short"),
                            subscription.first_charge.to_string(),
                        ))
                        .child(stat(
                            t!("subscriptions.paid"),
                            t!(
                                "subscriptions.paid_value",
                                count = subscription.paid_count(today),
                                amount = ui::money(
                                    subscription.paid_total(today),
                                    subscription.currency,
                                    hidden
                                )
                            )
                            .into_owned(),
                        ))
                        .when_some(card, |row, card| {
                            row.child(stat(t!("subscriptions.card"), card))
                        }),
                )
                .when_some(subscription.note.clone(), |column, note| {
                    column.child(ui::caption(note, cx))
                })
        });

        let amount_text = ui::money(subscription.amount, subscription.currency, hidden);
        let _ = (convert, display);
        v_flex()
            .id(SharedString::from(format!("subscription-{id}")))
            .test_support()
            .child(
                h_flex()
                    .id(SharedString::from(format!("subscription-row-{id}")))
                    .test_support()
                    .gap_3()
                    .px_2()
                    .py_2()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|row| row.bg(cx.theme().secondary))
                    .when(expanded, |row| row.bg(cx.theme().secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.expanded = if expanded {
                            None
                        } else {
                            Some((Destination::Subscriptions, id))
                        };
                        cx.notify();
                    }))
                    .child(ui::subscription_avatar(
                        &subscription.name,
                        cx.theme().chart_1,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(subscription.name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if ending { warning } else { muted })
                                    .child(subtitle(subscription, today)),
                            ),
                    )
                    .child(div().w(px(120.)).child(ui::number(amount_text)))
                    .child(
                        div()
                            .w(px(96.))
                            .text_right()
                            .text_sm()
                            .text_color(if ending { warning } else { muted })
                            .child(state_text(subscription, today)),
                    )
                    .child(row_menu(
                        SharedString::from(format!("subscription-menu-{id}")),
                        t!("subscriptions.actions"),
                        actions,
                    )),
            )
            .children(detail)
            .into_any_element()
    }
}
