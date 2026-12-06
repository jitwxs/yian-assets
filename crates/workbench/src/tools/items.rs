//! 物品：按类别分组的清单，展开看购买记录和复购指标。

use rust_i18n::t;
use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::component::{
    ActiveTheme as _, IconName,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use ledger::Fiat;
use rust_decimal::Decimal;
use tools::{Item, ItemStatus, Purchase, Stored};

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
pub(crate) enum StatusFilter {
    #[default]
    All,
    InUse,
    Idle,
    Ended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sort {
    #[default]
    Recent,
    PerDay,
    Price,
}

#[derive(Default)]
pub(crate) struct Filter {
    pub status: StatusFilter,
    pub sort: Sort,
}

fn status_text(item: &Item) -> std::borrow::Cow<'static, str> {
    match item.status {
        ItemStatus::InUse => t!("item.status.in_use"),
        ItemStatus::Idle => t!("item.status.idle"),
        ItemStatus::Sold { .. } => t!("item.status.sold"),
        ItemStatus::Used { .. } => t!("item.status.used"),
    }
}

fn item_fields(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    existing: Option<&Item>,
    hidden: bool,
) -> Vec<Field> {
    let today = today();
    let name = existing.map_or_else(String::new, |i| i.name.clone());
    let single = existing.is_none_or(|i| i.purchases.len() == 1);
    let purchase = existing.map(|i| &i.purchases[0]);
    let mut fields = vec![Field::text(
        window,
        cx,
        "name",
        t!("assets.column.name"),
        name,
        t!("items.name_placeholder"),
    )];
    if single {
        fields.extend([
            Field::money(
                window,
                cx,
                "price",
                t!("items.price_total"),
                purchase.map_or_else(String::new, |p| decimal_text(p.price)),
                hidden,
            )
            .half(),
            Field::choice(
                "currency",
                t!("tools.currency"),
                Fiat::ALL.map(|f| f.code()),
                purchase
                    .and_then(|p| Fiat::ALL.iter().position(|f| *f == p.currency))
                    .unwrap_or(0),
            )
            .half(),
            Field::date(
                window,
                cx,
                "date",
                t!("items.bought_on"),
                purchase.map_or(today, |p| p.date).to_string(),
            )
            .half(),
            Field::text(
                window,
                cx,
                "quantity",
                t!("form_quantity"),
                purchase.map_or_else(|| "1".to_owned(), |p| decimal_text(p.quantity)),
                "1",
            )
            .half(),
        ]);
    }
    fields.extend([
        Field::date(
            window,
            cx,
            "warranty",
            t!("items.warranty_until"),
            existing
                .and_then(|i| i.warranty_until)
                .map(|d| d.to_string())
                .unwrap_or_default(),
        ),
        Field::text(
            window,
            cx,
            "note",
            t!("pdf.column.note"),
            existing.and_then(|i| i.note.clone()).unwrap_or_default(),
            t!("tools.optional"),
        ),
    ]);
    fields
}

fn parse_purchase(form: &Form, cx: &gpui_kit::App) -> Result<Purchase, String> {
    Ok(Purchase {
        date: parse_date(&form.text("date", cx), &t!("items.bought_on"))?,
        price: parse_decimal(&form.text("price", cx), &t!("items.price"))?,
        currency: Fiat::ALL[form.choice("currency")],
        quantity: if form.text("quantity", cx).is_empty() {
            Decimal::ONE
        } else {
            parse_decimal(&form.text("quantity", cx), &t!("form_quantity"))?
        },
    })
}

fn item_from_form(form: &Form, cx: &gpui_kit::App, base: Option<&Item>) -> Result<Item, String> {
    let purchases = match base {
        Some(base) if base.purchases.len() != 1 => base.purchases.clone(),
        _ => vec![parse_purchase(form, cx)?],
    };
    let item = Item {
        name: form.text("name", cx),
        purchases,
        status: base.map_or(ItemStatus::InUse, |b| b.status.clone()),
        warranty_until: parse_optional_date(
            &form.text("warranty", cx),
            &t!("items.warranty_until"),
        )?,
        note: optional_text(form.text("note", cx)),
    };
    item.validate()?;
    Ok(item)
}

fn edit(
    id: i64,
    change: impl FnOnce(&mut Item) -> Result<(), String>,
    cx: &mut gpui_kit::App,
) -> Result<(), String> {
    ToolsModel::global(cx).update(cx, |model, cx| model.edit_item(id, change, cx))
}

impl Shell {
    pub(crate) fn open_item_form(
        &self,
        existing: Option<Stored<Item>>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let hidden = self.preferences.read(cx).amounts_hidden();
        let fields = item_fields(window, cx, existing.as_ref().map(|s| &s.value), hidden);
        let id = existing.as_ref().map(|s| s.id);
        let base = existing.map(|s| s.value);
        open_form(
            FormSpec {
                id: "item",
                title: if id.is_some() {
                    t!("items.edit")
                } else {
                    t!("items.add")
                }
                .into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let item = item_from_form(form, cx, base.as_ref())?;
                    match id {
                        Some(id) => edit(
                            id,
                            |current| {
                                *current = item;
                                Ok(())
                            },
                            cx,
                        ),
                        None => ToolsModel::global(cx)
                            .update(cx, |model, cx| model.add_item(item, cx).map(|_| ())),
                    }
                }),
                preview: None,
                dialog: false,
            },
            window,
            cx,
        );
    }

    /// 再买一次：预填上次的数量、价格，日期为今天。
    fn open_repurchase(&self, stored: Stored<Item>, window: &mut Window, cx: &mut gpui_kit::App) {
        let hidden = self.preferences.read(cx).amounts_hidden();
        let last = stored.value.last_purchase().clone();
        let id = stored.id;
        let fields = vec![
            Field::date(
                window,
                cx,
                "date",
                t!("items.bought_on"),
                today().to_string(),
            )
            .half(),
            Field::text(
                window,
                cx,
                "quantity",
                t!("form_quantity"),
                decimal_text(last.quantity),
                "1",
            )
            .half(),
            Field::money(
                window,
                cx,
                "price",
                t!("items.price_total"),
                decimal_text(last.price),
                hidden,
            )
            .half(),
            Field::choice(
                "currency",
                t!("tools.currency"),
                Fiat::ALL.map(|f| f.code()),
                Fiat::ALL
                    .iter()
                    .position(|f| *f == last.currency)
                    .unwrap_or(0),
            )
            .half(),
        ];
        open_form(
            FormSpec {
                id: "item-repurchase",
                title: t!("items.repurchase_title", name = stored.value.name).into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let purchase = parse_purchase(form, cx)?;
                    edit(
                        id,
                        |item| {
                            item.purchases.push(purchase);
                            if !item.in_hand() {
                                item.status = ItemStatus::InUse;
                            }
                            Ok(())
                        },
                        cx,
                    )
                }),
                preview: None,
                dialog: false,
            },
            window,
            cx,
        );
    }

    fn open_sell(&self, stored: Stored<Item>, window: &mut Window, cx: &mut gpui_kit::App) {
        let hidden = self.preferences.read(cx).amounts_hidden();
        let id = stored.id;
        let fields = vec![
            Field::date(window, cx, "date", t!("items.sold_on"), today().to_string()).half(),
            Field::money(
                window,
                cx,
                "price",
                t!("items.sale_price"),
                String::new(),
                hidden,
            )
            .half(),
            Field::choice(
                "currency",
                t!("tools.currency"),
                Fiat::ALL.map(|f| f.code()),
                Fiat::ALL
                    .iter()
                    .position(|f| *f == stored.value.last_purchase().currency)
                    .unwrap_or(0),
            ),
        ];
        open_form(
            FormSpec {
                id: "item-sell",
                title: t!("items.sell_title", name = stored.value.name).into_owned(),
                submit_label: t!("items.sell").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let date = parse_date(&form.text("date", cx), &t!("items.sold_on"))?;
                    let price = parse_decimal(&form.text("price", cx), &t!("items.sale_price"))?;
                    let currency = Fiat::ALL[form.choice("currency")];
                    edit(
                        id,
                        |item| {
                            item.status = ItemStatus::Sold {
                                date,
                                price,
                                currency,
                            };
                            Ok(())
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

    fn open_finish(&self, stored: Stored<Item>, window: &mut Window, cx: &mut gpui_kit::App) {
        let id = stored.id;
        let fields = vec![Field::date(
            window,
            cx,
            "date",
            t!("items.used_up_on"),
            today().to_string(),
        )];
        open_form(
            FormSpec {
                id: "item-finish",
                title: t!("items.finish_title", name = stored.value.name).into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let date = parse_date(&form.text("date", cx), &t!("items.used_up_on"))?;
                    edit(
                        id,
                        |item| {
                            item.status = ItemStatus::Used { date };
                            Ok(())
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

    pub(crate) fn items_page(&self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tools = ToolsModel::global(cx);
        let data = tools.read(cx).snapshot();
        let unreadable = tools.read(cx).unreadable();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let display = self.preferences.read(cx).currency().fiat();
        let book = self.market.read(cx).book().clone();
        let today = today();
        let convert = converter(&book, today, display);
        let filter = &self.tools.items_filter;

        let add = Button::new("item-new")
            .primary()
            .icon(IconName::Plus)
            .label(t!("items.add"))
            .on_click(cx.listener(|this, _, window, cx| this.open_item_form(None, window, cx)));
        let header = page_header(t!("nav.items"), None, add, cx);
        if data.items.is_empty() {
            let shell = cx.weak_entity();
            let body = empty_state(
                "items-empty",
                t!("items.empty.title"),
                t!("items.empty.description"),
                t!("items.add"),
                move |window, cx| {
                    shell
                        .update(cx, |this, cx| this.open_item_form(None, window, cx))
                        .ok();
                },
                cx,
            );
            return page("items-page", header, body);
        }

        // 汇总只算在手。
        let in_hand: Vec<&Stored<Item>> = data.items.iter().filter(|i| i.value.in_hand()).collect();
        let costs: Vec<_> = in_hand
            .iter()
            .filter_map(|i| i.value.cost(today, &convert))
            .collect();
        let spent: Decimal = costs.iter().map(|c| c.spent).sum();
        let per_day: Decimal = costs.iter().map(|c| c.per_day).sum();
        let summary_card =
            |id: &'static str, label: std::borrow::Cow<'static, str>, value: String| {
                v_flex()
                    .id(id)
                    .test_support()
                    .flex_1()
                    .gap_1()
                    .p_4()
                    .rounded(px(12.))
                    .bg(cx.theme().secondary)
                    .child(ui::caption(label, cx))
                    .child(ui::number(value).text_xl().text_left())
            };
        let summary = h_flex()
            .gap_4()
            .child(summary_card(
                "items-count",
                t!("items.in_hand"),
                format!("{}", in_hand.len()),
            ))
            .child(summary_card(
                "items-spent",
                t!("items.spent"),
                ui::money(spent, display, hidden),
            ))
            .child(summary_card(
                "items-per-day",
                t!("items.per_day_total"),
                t!(
                    "items.per_day",
                    amount = ui::money(per_day, display, hidden)
                )
                .into_owned(),
            ));

        let status_options = [
            (StatusFilter::All, "all", t!("items.filter.all")),
            (StatusFilter::InUse, "in-use", t!("item.status.in_use")),
            (StatusFilter::Idle, "idle", t!("item.status.idle")),
            (StatusFilter::Ended, "ended", t!("subscription.state.ended")),
        ];
        let sort_options = [
            (Sort::Recent, "recent", t!("items.sort.recent")),
            (Sort::PerDay, "per-day", t!("pdf.column.daily_cost")),
            (Sort::Price, "price", t!("items.price")),
        ];
        let controls = h_flex()
            .gap_3()
            .items_center()
            .child(
                ui::range_chips(
                    "items-status",
                    status_options.clone().map(|(value, code, label)| {
                        ui::Toggle::new(SharedString::from(format!("items-status-{code}")))
                            .label(label)
                            .checked(filter.status == value)
                    }),
                )
                .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.tools.items_filter.status = status_options[index].0;
                        cx.notify();
                    }
                })),
            )
            .child(
                ui::range_chips(
                    "items-sort",
                    sort_options.clone().map(|(value, code, label)| {
                        ui::Toggle::new(SharedString::from(format!("items-sort-{code}")))
                            .label(label)
                            .checked(filter.sort == value)
                    }),
                )
                .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.tools.items_filter.sort = sort_options[index].0;
                        cx.notify();
                    }
                })),
            )
            .child(
                div()
                    .w(px(220.))
                    .child(Input::new(&self.tools.items_search)),
            );

        let query = self
            .tools
            .items_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let mut rows: Vec<&Stored<Item>> = data
            .items
            .iter()
            .filter(|i| match filter.status {
                StatusFilter::All => true,
                StatusFilter::InUse => matches!(i.value.status, ItemStatus::InUse),
                StatusFilter::Idle => matches!(i.value.status, ItemStatus::Idle),
                StatusFilter::Ended => !i.value.in_hand(),
            })
            .filter(|i| query.is_empty() || i.value.name.to_lowercase().contains(&query))
            .collect();
        match filter.sort {
            Sort::Recent => rows.sort_by_key(|i| std::cmp::Reverse(i.value.last_purchase().date)),
            Sort::PerDay => rows.sort_by_key(|i| {
                std::cmp::Reverse(
                    i.value
                        .cost(today, &convert)
                        .map(|c| c.per_day)
                        .unwrap_or_default(),
                )
            }),
            Sort::Price => rows.sort_by_key(|i| {
                std::cmp::Reverse(
                    i.value
                        .cost(today, &convert)
                        .map(|c| c.spent)
                        .unwrap_or_default(),
                )
            }),
        }
        let expanded = self
            .tools
            .expanded
            .filter(|(page, _)| *page == Destination::Items)
            .map(|(_, id)| id);
        let total: Decimal = rows
            .iter()
            .filter_map(|i| i.value.cost(today, &convert).map(|c| c.spent))
            .sum();
        let empty = rows.is_empty();
        let list: Vec<AnyElement> = rows
            .iter()
            .map(|stored| {
                self.item_row(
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
        let section = v_flex()
            .id("items-list")
            .test_support()
            .gap_1()
            .child(
                div()
                    .py_1()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!(
                        "items.count_total",
                        count = rows.len(),
                        amount = ui::money(total, display, hidden)
                    )),
            )
            .children(list);
        let body = v_flex()
            .gap_4()
            .pb_6()
            .children(unreadable_notice(unreadable, cx))
            .child(summary)
            .child(controls)
            .child(section)
            .when(empty, |column| {
                column.child(ui::caption(t!("items.no_match"), cx))
            });
        page("items-page", header, body)
    }

    #[allow(clippy::too_many_arguments)]
    fn item_row(
        &self,
        stored: &Stored<Item>,
        expanded: bool,
        convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
        display: Fiat,
        hidden: bool,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = &stored.value;
        let id = stored.id;
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let cost = item.cost(today, convert);
        let repurchase = item.repurchase(today, convert);
        let soon = item.warranty_soon(today, 30);
        let shell = cx.weak_entity();

        let mut subtitle: Vec<String> = Vec::new();
        if let Some(repurchase) = &repurchase {
            subtitle.push(t!("items.repurchased", count = repurchase.count - 1).into_owned());
        }
        if !item.in_hand() || matches!(item.status, ItemStatus::Idle) {
            subtitle.push(status_text(item).into_owned());
        }
        let warranty = item
            .warranty_until
            .filter(|until| *until >= today)
            .map(|until| t!("items.warranty_short", date = until.format("%m-%d")).into_owned());

        let shell_for = |action: fn(&Shell, Stored<Item>, &mut Window, &mut gpui_kit::App)| {
            let (shell, target) = (shell.clone(), stored.clone());
            move |window: &mut Window, cx: &mut gpui_kit::App| {
                let target = target.clone();
                shell
                    .update(cx, |this, cx| action(this, target, window, cx))
                    .ok();
            }
        };
        let mut actions = vec![
            MenuAction::new(
                t!("items.repurchase"),
                shell_for(|s, t, w, c| s.open_repurchase(t, w, c)),
            ),
            MenuAction::new(
                t!("common.edit"),
                shell_for(|s, t, w, c| s.open_item_form(Some(t), w, c)),
            ),
        ];
        if matches!(item.status, ItemStatus::InUse) {
            actions.push(MenuAction::new(t!("items.mark_idle"), move |window, cx| {
                report(
                    edit(
                        id,
                        |i| {
                            i.status = ItemStatus::Idle;
                            Ok(())
                        },
                        cx,
                    ),
                    window,
                    cx,
                );
            }));
        }
        if matches!(item.status, ItemStatus::Idle) {
            actions.push(MenuAction::new(
                t!("items.mark_in_use"),
                move |window, cx| {
                    report(
                        edit(
                            id,
                            |i| {
                                i.status = ItemStatus::InUse;
                                Ok(())
                            },
                            cx,
                        ),
                        window,
                        cx,
                    );
                },
            ));
        }
        if item.in_hand() {
            actions.push(MenuAction::new(
                t!("items.sell_menu"),
                shell_for(|s, t, w, c| s.open_sell(t, w, c)),
            ));
            actions.push(MenuAction::new(
                t!("items.finish_menu"),
                shell_for(|s, t, w, c| s.open_finish(t, w, c)),
            ));
        }
        let name = item.name.clone();
        actions.push(
            MenuAction::new(t!("common.delete"), move |window, cx| {
                confirm_delete(
                    t!("items.delete_title", name = name).into_owned(),
                    t!("items.delete_description"),
                    window,
                    cx,
                    move |window, cx| {
                        let result =
                            ToolsModel::global(cx).update(cx, |m, cx| m.delete_item(id, cx));
                        report(result, window, cx);
                    },
                );
            })
            .danger(),
        );

        let right = match (&repurchase, &cost) {
            (Some(r), _) => v_flex()
                .items_end()
                .child(ui::number(
                    t!(
                        "items.average",
                        amount = ui::money(r.unit_price, display, hidden)
                    )
                    .into_owned(),
                ))
                .child(ui::caption(
                    t!("items.every_days", days = r.interval_days.round()),
                    cx,
                ))
                .into_any_element(),
            (None, Some(c)) => v_flex()
                .items_end()
                .child(ui::number(ui::money(c.spent, display, hidden)))
                .child(ui::caption(
                    t!(
                        "items.daily",
                        amount = ui::money(c.per_day, display, hidden)
                    ),
                    cx,
                ))
                .into_any_element(),
            _ => ui::number("—").into_any_element(),
        };

        let detail = expanded.then(|| {
            let stat = |label: std::borrow::Cow<'static, str>, value: String| {
                v_flex()
                    .gap_1()
                    .child(ui::caption(label, cx))
                    .child(ui::number(value).text_left())
            };
            let mut purchases = item.purchases.clone();
            purchases.sort_by_key(|p| std::cmp::Reverse(p.date));
            v_flex()
                .id(SharedString::from(format!("item-detail-{id}")))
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
                            t!("items.days_used"),
                            t!("common.days", count = item.days_used(today)).into_owned(),
                        ))
                        .when_some(cost, |row, c| {
                            row.child(stat(
                                t!("items.net_cost"),
                                ui::money(c.net, display, hidden),
                            ))
                            .child(stat(
                                t!("pdf.column.daily_cost"),
                                ui::money(c.per_day, display, hidden),
                            ))
                            .when(!c.recovered.is_zero(), |row| {
                                row.child(stat(
                                    t!("items.recovered"),
                                    ui::money(c.recovered, display, hidden),
                                ))
                            })
                        })
                        .when_some(item.warranty_until, |row, until| {
                            row.child(stat(t!("items.warranty_until"), until.to_string()))
                        })
                        .when_some(repurchase, |row, r| {
                            row.child(stat(
                                t!("items.unit_price"),
                                ui::money(r.unit_price, display, hidden),
                            ))
                            .child(stat(
                                t!("items.restock_cycle"),
                                t!("common.days", count = r.interval_days.round()).into_owned(),
                            ))
                            .child(stat(t!("items.next"), r.next.to_string()))
                            .child(stat(
                                t!("items.per_year"),
                                ui::money(r.per_year, display, hidden),
                            ))
                        }),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(ui::caption(t!("items.purchases"), cx))
                        .children(purchases.iter().map(|p| {
                            h_flex()
                                .gap_4()
                                .text_sm()
                                .child(div().w(px(96.)).child(p.date.to_string()))
                                .child(
                                    div()
                                        .w(px(60.))
                                        .child(format!("× {}", decimal_text(p.quantity))),
                                )
                                .child(ui::number(ui::money(p.price, p.currency, hidden)))
                        })),
                )
                .when_some(item.note.clone(), |column, note| {
                    column.child(ui::caption(note, cx))
                })
        });

        v_flex()
            .id(SharedString::from(format!("item-{id}")))
            .test_support()
            .child(
                h_flex()
                    .id(SharedString::from(format!("item-row-{id}")))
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
                            Some((Destination::Items, id))
                        };
                        cx.notify();
                    }))
                    .child(ui::item_avatar(&item.name, cx.theme().chart_3))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(item.name.clone()))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .child(div().text_color(muted).child(subtitle.join(" · ")))
                                    .when_some(warranty, |row, text| {
                                        row.child(
                                            div()
                                                .text_color(if soon { warning } else { muted })
                                                .child(format!("· {text}")),
                                        )
                                    }),
                            ),
                    )
                    .child(div().min_w(px(140.)).child(right))
                    .child(row_menu(
                        SharedString::from(format!("item-menu-{id}")),
                        t!("items.actions"),
                        actions,
                    )),
            )
            .children(detail)
            .into_any_element()
    }
}
