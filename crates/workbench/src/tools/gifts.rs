//! 礼金：人情往来的汇总，按人、按事项和明细三种看法，以及记一笔的表单。

use rust_i18n::t;
use std::collections::HashMap;
use std::rc::Rc;

use chrono::{Datelike, NaiveDate};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use ledger::Fiat;
use rust_decimal::Decimal;
use tools::{
    Balance, Collection, Contact, Direction, Event, Gift, Occasion, Period, Present, Relation,
    Stored,
};

use super::common::{
    Field, Form, FormSpec, MenuAction, Submit, confirm_delete, decimal_text, empty_state,
    menu_button, open_form, open_form_with, optional_text, page, page_header, parse_date,
    parse_decimal, parse_optional_decimal, report, row_menu, unreadable_notice,
};
use super::{converter, today};
use crate::navigation::Destination;
use crate::shell::Shell;
use crate::tools_model::ToolsModel;
use crate::ui;

/// 三种看法。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    People,
    Events,
    Records,
}

/// 统计范围。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Range {
    ThisYear,
    LastYear,
    #[default]
    All,
}

impl Range {
    fn period(self, today: NaiveDate) -> Period {
        match self {
            Self::ThisYear => Period::Year(today.year()),
            Self::LastYear => Period::Year(today.year() - 1),
            Self::All => Period::All,
        }
    }
}

/// 按人排序。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sort {
    #[default]
    Recent,
    Difference,
}

/// 明细里只看收礼或送礼。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Only {
    #[default]
    All,
    Received,
    Given,
}

#[derive(Default)]
pub(crate) struct View {
    pub tab: Tab,
    pub range: Range,
    pub sort: Sort,
    pub only: Only,
    /// 按事项里展开的那一场。
    pub event: Option<String>,
}

/// 打开表单时预先填好的内容。
#[derive(Clone, Debug, Default)]
pub(crate) struct Preset {
    pub direction: Option<Direction>,
    pub date: Option<NaiveDate>,
    pub contact: Option<String>,
    pub occasion: Option<Occasion>,
    pub title: Option<String>,
}

/// 礼的文字：现金写金额，物品写名称和估值。
fn present_text(present: &Present, hidden: bool) -> String {
    match present {
        Present::Cash { amount, currency } => ui::money(*amount, *currency, hidden),
        Present::Goods {
            name,
            value: Some(value),
            currency,
        } => t!(
            "gifts.goods_valued",
            name = name,
            value = ui::money(*value, *currency, hidden)
        )
        .into_owned(),
        Present::Goods { name, .. } => t!("gifts.goods_unvalued", name = name).into_owned(),
    }
}

/// 人情差额的说法。
fn difference_text(difference: Decimal, currency: Fiat, hidden: bool) -> String {
    if difference.is_zero() {
        t!("gifts.even").into_owned()
    } else if difference.is_sign_positive() {
        t!(
            "gifts.they_gave_more",
            amount = ui::money(difference, currency, hidden)
        )
        .into_owned()
    } else {
        t!(
            "gifts.i_gave_more",
            amount = ui::money(-difference, currency, hidden)
        )
        .into_owned()
    }
}

/// 名字的第一个字，做头像。
fn initial_avatar(name: &str, color: gpui_kit::Hsla) -> gpui_kit::Div {
    let initial: String = name.trim().chars().take(1).collect();
    h_flex()
        .size_8()
        .flex_shrink_0()
        .justify_center()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_color(color)
        .text_sm()
        .child(initial)
}

/// 收 / 送的小标签。
fn direction_tag(direction: Direction, cx: &App) -> gpui_kit::Div {
    let color = match direction {
        Direction::Received => cx.theme().chart_2,
        Direction::Given => cx.theme().chart_1,
    };
    div()
        .flex_shrink_0()
        .px_2()
        .rounded(px(6.))
        .bg(color.opacity(0.14))
        .text_xs()
        .text_color(color)
        .child(direction.label())
}

/// 人员名字，按最近往来排在前面，表单里做建议。
fn names_by_recent(data: &Collection) -> Vec<String> {
    let mut contacts: Vec<(&Stored<Contact>, Option<NaiveDate>)> = data
        .contacts
        .iter()
        .map(|contact| {
            let last = data
                .gifts
                .iter()
                .filter(|gift| gift.value.contact == contact.id)
                .map(|gift| gift.value.date)
                .max();
            (contact, last)
        })
        .collect();
    contacts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.id.cmp(&b.0.id)));
    contacts
        .into_iter()
        .map(|(contact, _)| contact.value.name.clone())
        .collect()
}

/// 每个人的往来摘要，选好人员后显示在表单下方，帮着定金额。
fn summaries(
    data: &Collection,
    convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
    display: Fiat,
    hidden: bool,
) -> HashMap<String, String> {
    let balances = tools::balances(&data.contacts, &data.gifts, Period::All, convert);
    data.contacts
        .iter()
        .zip(balances)
        .map(|(contact, balance)| {
            let text = if balance.totals.count() == 0 {
                t!("gifts.summary_none", name = contact.value.name).into_owned()
            } else {
                let mut text = t!(
                    "gifts.summary",
                    name = contact.value.name,
                    count = balance.totals.count(),
                    received = ui::money(balance.totals.received, display, hidden),
                    given = ui::money(balance.totals.given, display, hidden)
                )
                .into_owned();
                if let Some(last) = data
                    .gifts
                    .iter()
                    .filter(|gift| gift.value.contact == contact.id)
                    .max_by_key(|gift| (gift.value.date, gift.id))
                {
                    text.push(' ');
                    text.push_str(&t!(
                        "gifts.summary_last",
                        date = last.value.date,
                        direction = last.value.direction.label(),
                        event = last.value.event_name(),
                        present = present_text(&last.value.present, hidden)
                    ));
                }
                text
            };
            (contact.value.name.trim().to_owned(), text)
        })
        .collect()
}

fn gift_fields(
    window: &mut Window,
    cx: &mut App,
    existing: Option<&Gift>,
    preset: &Preset,
    data: &Collection,
    hidden: bool,
) -> Vec<Field> {
    let direction = existing
        .map(|gift| gift.direction)
        .or(preset.direction)
        .unwrap_or(Direction::Given);
    let date = existing
        .map(|gift| gift.date)
        .or(preset.date)
        .unwrap_or_else(today);
    let contact = existing
        .and_then(|gift| data.contact(gift.contact))
        .map(|contact| contact.name.clone())
        .or_else(|| preset.contact.clone())
        .unwrap_or_default();
    let occasion = existing
        .map(|gift| gift.occasion)
        .or(preset.occasion)
        .unwrap_or(Occasion::Wedding);
    let title = existing
        .and_then(|gift| gift.title.clone())
        .or_else(|| preset.title.clone())
        .unwrap_or_default();
    let (kind, amount, goods, value, currency) = match existing.map(|gift| &gift.present) {
        Some(Present::Cash { amount, currency }) => (
            0,
            decimal_text(*amount),
            String::new(),
            String::new(),
            *currency,
        ),
        Some(Present::Goods {
            name,
            value,
            currency,
        }) => (
            1,
            String::new(),
            name.clone(),
            value.map(decimal_text).unwrap_or_default(),
            *currency,
        ),
        None => (0, String::new(), String::new(), String::new(), Fiat::Cny),
    };
    let currency = Fiat::ALL.iter().position(|f| *f == currency).unwrap_or(0);
    let note = existing
        .and_then(|gift| gift.note.clone())
        .unwrap_or_default();
    let known: Vec<String> = data
        .contacts
        .iter()
        .map(|contact| contact.value.name.trim().to_owned())
        .collect();

    vec![
        Field::choice(
            "direction",
            t!("gifts.direction"),
            Direction::ALL.map(|d| d.label()),
            Direction::ALL
                .iter()
                .position(|d| *d == direction)
                .unwrap_or(0),
        ),
        Field::date(window, cx, "date", t!("gifts.date"), date.to_string()),
        Field::suggest(
            window,
            cx,
            "contact",
            t!("gifts.contact"),
            contact,
            t!("gifts.contact_placeholder"),
            names_by_recent(data),
        ),
        Field::choice(
            "relation",
            t!("gifts.relation"),
            Relation::ALL.map(|r| r.label()),
            Relation::ALL.len() - 1,
        )
        .hint(t!("gifts.relation_hint"))
        .show_when(move |form, cx| {
            let name = form.text("contact", cx);
            !name.is_empty() && !known.contains(&name)
        }),
        Field::choice(
            "occasion",
            t!("gifts.occasion"),
            Occasion::ALL.map(|o| o.label()),
            Occasion::ALL
                .iter()
                .position(|o| *o == occasion)
                .unwrap_or(0),
        ),
        Field::text(
            window,
            cx,
            "title",
            t!("gifts.title"),
            title,
            t!("gifts.title_placeholder"),
        ),
        Field::choice(
            "kind",
            t!("gifts.kind"),
            [t!("gifts.kind.cash"), t!("gifts.kind.goods")],
            kind,
        ),
        Field::text(
            window,
            cx,
            "goods",
            t!("gifts.goods"),
            goods,
            t!("gifts.goods_placeholder"),
        )
        .show_if("kind", 1),
        Field::money(window, cx, "amount", t!("gifts.amount"), amount, hidden)
            .half()
            .show_if("kind", 0),
        Field::money(window, cx, "value", t!("gifts.value"), value, hidden)
            .half()
            .show_if("kind", 1),
        Field::choice(
            "currency",
            t!("tools.currency"),
            Fiat::ALL.map(|f| f.code()),
            currency,
        )
        .half(),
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

/// 表单里的人员名字和新建时的关系。
struct Parsed {
    gift: Gift,
    contact: String,
    relation: Relation,
}

fn gift_from_form(form: &Form, cx: &App) -> Result<Parsed, String> {
    let contact = form.text("contact", cx);
    if contact.is_empty() {
        return Err(t!("gifts.contact_required").into_owned());
    }
    let currency = Fiat::ALL[form.choice("currency")];
    let present = if form.choice("kind") == 0 {
        Present::Cash {
            amount: parse_decimal(&form.text("amount", cx), &t!("gifts.amount"))?,
            currency,
        }
    } else {
        Present::Goods {
            name: form.text("goods", cx),
            value: parse_optional_decimal(&form.text("value", cx), &t!("gifts.value"))?,
            currency,
        }
    };
    let gift = Gift {
        direction: Direction::ALL[form.choice("direction")],
        date: parse_date(&form.text("date", cx), &t!("gifts.date"))?,
        occasion: Occasion::ALL[form.choice("occasion")],
        title: optional_text(form.text("title", cx)),
        contact: 0,
        present,
        note: optional_text(form.text("note", cx)),
    };
    gift.validate()?;
    if gift.date > today() {
        return Err(t!("gifts.future_date").into_owned());
    }
    Ok(Parsed {
        gift,
        contact,
        relation: Relation::ALL[form.choice("relation")],
    })
}

/// 保存表单：人员不存在就先建档。`id` 为 `None` 是新增。
fn save_gift(id: Option<i64>, form: &Form, cx: &mut App) -> Result<Parsed, String> {
    let mut parsed = gift_from_form(form, cx)?;
    let model = ToolsModel::global(cx);
    let existing = model
        .read(cx)
        .data()
        .contact_named(&parsed.contact)
        .map(|stored| stored.id);
    let contact = match existing {
        Some(contact) => contact,
        None => model.update(cx, |model, cx| {
            model.add_contact(
                Contact {
                    name: parsed.contact.clone(),
                    relation: parsed.relation,
                    note: None,
                },
                cx,
            )
        })?,
    };
    parsed.gift.contact = contact;
    let gift = parsed.gift.clone();
    model.update(cx, |model, cx| match id {
        Some(id) => model.replace_gift(id, gift, cx),
        None => model.add_gift(gift, cx).map(|_| ()),
    })?;
    Ok(parsed)
}

impl Shell {
    pub(crate) fn open_gift_form(
        &self,
        existing: Option<Stored<Gift>>,
        preset: Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = ToolsModel::global(cx).read(cx).snapshot();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let display = self.preferences.read(cx).currency().fiat();
        let book = self.market.read(cx).book().clone();
        let convert = converter(&book, today(), display);
        let summaries = summaries(&data, &convert, display, hidden);
        let fields = gift_fields(
            window,
            cx,
            existing.as_ref().map(|s| &s.value),
            &preset,
            &data,
            hidden,
        );
        let id = existing.as_ref().map(|s| s.id);
        let spec = FormSpec {
            id: "gift",
            title: if id.is_some() {
                t!("gifts.edit")
            } else {
                t!("gifts.new")
            }
            .into_owned(),
            submit_label: t!("common.save").into(),
            form: Form::new(fields),
            submit: Rc::new(move |form, _, cx| save_gift(id, form, cx).map(|_| ())),
            preview: Some(Rc::new(move |form, cx| {
                let name = form.text("contact", cx);
                if name.is_empty() {
                    return None;
                }
                Some(
                    summaries
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| t!("gifts.new_contact", name = name).into_owned()),
                )
            })),
            dialog: false,
        };
        // 新增时可以连着记：保存后再开一张，日期、类型、说明和方向沿用。
        let again: Option<(SharedString, Submit)> = id.is_none().then(|| {
            let shell = cx.weak_entity();
            let submit: Submit = Rc::new(move |form, window, cx| {
                let parsed = save_gift(None, form, cx)?;
                let preset = Preset {
                    direction: Some(parsed.gift.direction),
                    date: Some(parsed.gift.date),
                    contact: None,
                    occasion: Some(parsed.gift.occasion),
                    title: parsed.gift.title,
                };
                let shell = shell.clone();
                window.defer(cx, move |window, cx| {
                    shell
                        .update(cx, |this, cx| this.open_gift_form(None, preset, window, cx))
                        .ok();
                });
                Ok(())
            });
            (t!("gifts.save_and_next").into(), submit)
        });
        open_form_with(spec, again, window, cx);
    }

    fn open_contact_form(&self, stored: Stored<Contact>, window: &mut Window, cx: &mut App) {
        let id = stored.id;
        let contact = stored.value;
        let fields = vec![
            Field::text(
                window,
                cx,
                "name",
                t!("gifts.contact"),
                contact.name.clone(),
                t!("gifts.contact_placeholder"),
            ),
            Field::choice(
                "relation",
                t!("gifts.relation"),
                Relation::ALL.map(|r| r.label()),
                Relation::ALL
                    .iter()
                    .position(|r| *r == contact.relation)
                    .unwrap_or(0),
            ),
            Field::text(
                window,
                cx,
                "note",
                t!("pdf.column.note"),
                contact.note.clone().unwrap_or_default(),
                t!("tools.optional"),
            ),
        ];
        open_form(
            FormSpec {
                id: "gift-contact",
                title: t!("gifts.edit_contact").into_owned(),
                submit_label: t!("common.save").into(),
                form: Form::new(fields),
                submit: Rc::new(move |form, _, cx| {
                    let contact = Contact {
                        name: form.text("name", cx),
                        relation: Relation::ALL[form.choice("relation")],
                        note: optional_text(form.text("note", cx)),
                    };
                    ToolsModel::global(cx)
                        .update(cx, |model, cx| model.replace_contact(id, contact, cx))
                }),
                preview: None,
                dialog: true,
            },
            window,
            cx,
        );
    }

    /// 页面上「记一笔」之类按钮的点击：打开表单。
    fn gift_opener(
        &self,
        preset: Preset,
        cx: &mut Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let shell = cx.weak_entity();
        move |window, cx| {
            let preset = preset.clone();
            shell
                .update(cx, |this, cx| this.open_gift_form(None, preset, window, cx))
                .ok();
        }
    }

    pub(crate) fn gifts_page(&self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tools = ToolsModel::global(cx);
        let data = tools.read(cx).snapshot();
        let unreadable = tools.read(cx).unreadable();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let display = self.preferences.read(cx).currency().fiat();
        let book = self.market.read(cx).book().clone();
        let today = today();
        let view = &self.tools.gifts_view;

        let given = |direction| Preset {
            direction: Some(direction),
            ..Preset::default()
        };
        let add_actions = vec![
            MenuAction::new(
                t!("gifts.new_given"),
                self.gift_opener(given(Direction::Given), cx),
            ),
            MenuAction::new(
                t!("gifts.new_received"),
                self.gift_opener(given(Direction::Received), cx),
            ),
        ];
        let header_button = Button::new("gift-new")
            .primary()
            .icon(IconName::Plus)
            .label(t!("gifts.new"));
        let header = page_header(
            t!("nav.gifts"),
            None,
            menu_button(header_button, add_actions),
            cx,
        );
        if data.gifts.is_empty() && data.contacts.is_empty() {
            let body = empty_state(
                "gifts-empty",
                t!("gifts.empty.title"),
                t!("gifts.empty.description"),
                t!("gifts.new"),
                self.gift_opener(Preset::default(), cx),
                cx,
            );
            return page("gifts-page", header, body);
        }

        let convert = converter(&book, today, display);
        let period = view.range.period(today);
        let shown: Vec<&Gift> = data
            .gifts
            .iter()
            .map(|stored| &stored.value)
            .filter(|gift| period.contains(gift.date))
            .collect();
        let totals = tools::totals(shown.iter().copied(), &convert);
        let people = data
            .contacts
            .iter()
            .filter(|contact| shown.iter().any(|gift| gift.contact == contact.id))
            .count();

        let range = ui::range_chips(
            "gifts-range",
            [
                (
                    Range::ThisYear,
                    "gifts-range-this",
                    t!("gifts.range.this_year"),
                ),
                (
                    Range::LastYear,
                    "gifts-range-last",
                    t!("gifts.range.last_year"),
                ),
                (Range::All, "gifts-range-all", t!("gifts.range.all")),
            ]
            .map(|(range, id, label)| {
                ui::Toggle::new(id)
                    .label(label)
                    .checked(view.range == range)
            }),
        )
        .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
            if let Some(index) = checked.iter().position(|on| *on) {
                this.tools.gifts_view.range = [Range::ThisYear, Range::LastYear, Range::All][index];
                this.tools.gifts_view.event = None;
                cx.notify();
            }
        }));

        let stat = |label: std::borrow::Cow<'static, str>, value: String, note: String| {
            v_flex()
                .gap_1()
                .child(ui::caption(label, cx))
                .child(ui::number(value).text_xl().text_left())
                .child(ui::caption(note, cx))
        };
        let net = totals.net();
        let net_text = if hidden || net.is_sign_negative() || net.is_zero() {
            ui::money(net, display, hidden)
        } else {
            format!("+{}", ui::money(net, display, hidden))
        };
        let mut notes = Vec::new();
        if totals.unvalued > 0 {
            notes.push(t!("gifts.unvalued", count = totals.unvalued).into_owned());
        }
        if totals.unconverted > 0 {
            notes.push(t!("gifts.unconverted", count = totals.unconverted).into_owned());
        }
        let summary = v_flex()
            .id("gifts-summary")
            .test_support()
            .gap_3()
            .child(
                h_flex()
                    .gap_8()
                    .flex_wrap()
                    .child(stat(
                        t!("gifts.total_received"),
                        ui::money(totals.received, display, hidden),
                        t!("gifts.count", count = totals.received_count).into_owned(),
                    ))
                    .child(stat(
                        t!("gifts.total_given"),
                        ui::money(totals.given, display, hidden),
                        t!("gifts.count", count = totals.given_count).into_owned(),
                    ))
                    .child(stat(
                        t!("gifts.net"),
                        net_text,
                        t!("gifts.net_hint").into_owned(),
                    ))
                    .child(stat(
                        t!("gifts.people"),
                        people.to_string(),
                        t!("gifts.people_total", count = data.contacts.len()).into_owned(),
                    )),
            )
            .when(!notes.is_empty(), |column| {
                column.child(ui::caption(notes.join(" "), cx))
            });

        let tabs = ui::range_chips(
            "gifts-tab",
            [
                (Tab::People, "gifts-tab-people", t!("gifts.tab.people")),
                (Tab::Events, "gifts-tab-events", t!("gifts.tab.events")),
                (Tab::Records, "gifts-tab-records", t!("gifts.tab.records")),
            ]
            .map(|(tab, id, label)| ui::Toggle::new(id).label(label).checked(view.tab == tab)),
        )
        .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
            if let Some(index) = checked.iter().position(|on| *on) {
                this.tools.gifts_view.tab = [Tab::People, Tab::Events, Tab::Records][index];
                cx.notify();
            }
        }));
        let extra = match view.tab {
            Tab::People => Some(
                ui::range_chips(
                    "gifts-sort",
                    [
                        (Sort::Recent, "gifts-sort-recent", t!("gifts.sort.recent")),
                        (
                            Sort::Difference,
                            "gifts-sort-difference",
                            t!("gifts.sort.difference"),
                        ),
                    ]
                    .map(|(sort, id, label)| {
                        ui::Toggle::new(id).label(label).checked(view.sort == sort)
                    }),
                )
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.tools.gifts_view.sort = [Sort::Recent, Sort::Difference][index];
                        cx.notify();
                    }
                })),
            ),
            Tab::Records => Some(
                ui::range_chips(
                    "gifts-only",
                    [
                        (Only::All, "gifts-only-all", t!("gifts.only.all")),
                        (
                            Only::Received,
                            "gifts-only-received",
                            Direction::Received.label(),
                        ),
                        (Only::Given, "gifts-only-given", Direction::Given.label()),
                    ]
                    .map(|(only, id, label)| {
                        ui::Toggle::new(id).label(label).checked(view.only == only)
                    }),
                )
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.tools.gifts_view.only =
                            [Only::All, Only::Received, Only::Given][index];
                        cx.notify();
                    }
                })),
            ),
            Tab::Events => None,
        };
        let controls = h_flex()
            .gap_3()
            .items_center()
            .flex_wrap()
            .child(tabs)
            .children(extra)
            .child(
                div()
                    .w(px(220.))
                    .child(Input::new(&self.tools.gifts_search)),
            );

        let query = self
            .tools
            .gifts_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let list = match view.tab {
            Tab::People => self.gift_people(&data, period, &query, &convert, display, hidden, cx),
            Tab::Events => self.gift_events(&data, period, &query, &convert, display, hidden, cx),
            Tab::Records => self.gift_records(&data, period, &query, hidden, cx),
        };

        let body = v_flex()
            .gap_4()
            .pb_6()
            .children(unreadable_notice(unreadable, cx))
            .child(range)
            .child(summary)
            .child(controls)
            .child(list);
        page("gifts-page", header, body)
    }

    /// 按人：收、送、差额，点开看和这个人的全部往来。
    #[allow(clippy::too_many_arguments)]
    fn gift_people(
        &self,
        data: &Collection,
        period: Period,
        query: &str,
        convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
        display: Fiat,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows: Vec<(&Stored<Contact>, Balance)> = data
            .contacts
            .iter()
            .zip(tools::balances(
                &data.contacts,
                &data.gifts,
                period,
                convert,
            ))
            .filter(|(_, balance)| period == Period::All || balance.totals.count() > 0)
            .filter(|(contact, _)| {
                query.is_empty()
                    || contact.value.name.to_lowercase().contains(query)
                    || contact
                        .value
                        .relation
                        .label()
                        .to_lowercase()
                        .contains(query)
                    || contact
                        .value
                        .note
                        .as_ref()
                        .is_some_and(|note| note.to_lowercase().contains(query))
            })
            .collect();
        match self.tools.gifts_view.sort {
            Sort::Recent => rows.sort_by(|a, b| b.1.last.cmp(&a.1.last).then(a.0.id.cmp(&b.0.id))),
            Sort::Difference => rows.sort_by(|a, b| {
                b.1.difference()
                    .abs()
                    .cmp(&a.1.difference().abs())
                    .then(a.0.id.cmp(&b.0.id))
            }),
        }
        if rows.is_empty() {
            return ui::caption(t!("gifts.no_match"), cx).into_any_element();
        }
        let expanded = self
            .tools
            .expanded
            .filter(|(page, _)| *page == Destination::Gifts)
            .map(|(_, id)| id);
        v_flex()
            .id("gifts-people")
            .test_support()
            .gap_1()
            .children(rows.into_iter().map(|(contact, balance)| {
                self.contact_row(
                    contact,
                    &balance,
                    expanded == Some(contact.id),
                    data,
                    display,
                    hidden,
                    cx,
                )
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn contact_row(
        &self,
        stored: &Stored<Contact>,
        balance: &Balance,
        expanded: bool,
        data: &Collection,
        display: Fiat,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = stored.id;
        let contact = &stored.value;
        let muted = cx.theme().muted_foreground;
        let name = contact.name.clone();
        let with = |direction: Direction| Preset {
            direction: Some(direction),
            contact: Some(name.clone()),
            ..Preset::default()
        };
        let shell = cx.weak_entity();
        let gift_count = data
            .gifts
            .iter()
            .filter(|gift| gift.value.contact == id)
            .count();
        let actions = vec![
            MenuAction::new(
                t!("gifts.give"),
                self.gift_opener(with(Direction::Given), cx),
            ),
            MenuAction::new(
                t!("gifts.receive"),
                self.gift_opener(with(Direction::Received), cx),
            ),
            {
                let (shell, target) = (shell.clone(), stored.clone());
                MenuAction::new(t!("gifts.edit_contact"), move |window, cx| {
                    let target = target.clone();
                    shell
                        .update(cx, |this, cx| this.open_contact_form(target, window, cx))
                        .ok();
                })
            },
            {
                let name = name.clone();
                MenuAction::new(t!("common.delete"), move |window, cx| {
                    confirm_delete(
                        t!("gifts.delete_contact_title", name = name).into_owned(),
                        if gift_count > 0 {
                            t!("gifts.delete_contact_description", count = gift_count)
                        } else {
                            t!("tools.delete_description")
                        },
                        window,
                        cx,
                        move |window, cx| {
                            let result = ToolsModel::global(cx)
                                .update(cx, |model, cx| model.delete_contact(id, cx));
                            report(result, window, cx);
                        },
                    );
                })
                .danger()
            },
        ];

        let mut subtitle = vec![contact.relation.label().into_owned()];
        if balance.totals.count() > 0 {
            subtitle.push(t!("gifts.times", count = balance.totals.count()).into_owned());
        }
        if let Some(last) = balance.last {
            subtitle.push(t!("gifts.last_on", date = last).into_owned());
        }

        let detail = expanded.then(|| {
            let mut history: Vec<&Stored<Gift>> = data
                .gifts
                .iter()
                .filter(|gift| gift.value.contact == id)
                .collect();
            history.sort_by_key(|gift| std::cmp::Reverse((gift.value.date, gift.id)));
            v_flex()
                .id(SharedString::from(format!("gift-contact-detail-{id}")))
                .test_support()
                .gap_1()
                .p_3()
                .ml_10()
                .rounded(px(8.))
                .bg(cx.theme().secondary)
                .when_some(contact.note.clone(), |column, note| {
                    column.child(ui::caption(note, cx))
                })
                .when(history.is_empty(), |column| {
                    column.child(ui::caption(t!("gifts.no_history"), cx))
                })
                .children(
                    history
                        .into_iter()
                        .map(|gift| self.gift_line(gift, false, data, hidden, cx)),
                )
                .child(
                    h_flex().gap_2().pt_1().child(
                        Button::new(SharedString::from(format!("gift-contact-give-{id}")))
                            .outline()
                            .small()
                            .icon(IconName::Plus)
                            .label(t!("gifts.give"))
                            .on_click({
                                let open = self.gift_opener(with(Direction::Given), cx);
                                move |_, window, cx| open(window, cx)
                            }),
                    ),
                )
        });

        v_flex()
            .id(SharedString::from(format!("gift-contact-{id}")))
            .test_support()
            .child(
                h_flex()
                    .id(SharedString::from(format!("gift-contact-row-{id}")))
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
                            Some((Destination::Gifts, id))
                        };
                        cx.notify();
                    }))
                    .child(initial_avatar(&contact.name, cx.theme().chart_3))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(contact.name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(subtitle.join(" · ")),
                            ),
                    )
                    .child(
                        v_flex()
                            .w(px(120.))
                            .child(ui::caption(Direction::Received.label(), cx).text_right())
                            .child(ui::number(ui::money(
                                balance.totals.received,
                                display,
                                hidden,
                            ))),
                    )
                    .child(
                        v_flex()
                            .w(px(120.))
                            .child(ui::caption(Direction::Given.label(), cx).text_right())
                            .child(ui::number(ui::money(balance.totals.given, display, hidden))),
                    )
                    .child(
                        div()
                            .w(px(140.))
                            .text_right()
                            .text_sm()
                            .text_color(if balance.difference().is_zero() {
                                muted
                            } else {
                                cx.theme().foreground
                            })
                            .child(difference_text(balance.difference(), display, hidden)),
                    )
                    .child(row_menu(
                        SharedString::from(format!("gift-contact-menu-{id}")),
                        t!("gifts.actions"),
                        actions,
                    )),
            )
            .children(detail)
            .into_any_element()
    }

    /// 按事项：同一天、同一类型、同一说明的往来归为一场。
    #[allow(clippy::too_many_arguments)]
    fn gift_events(
        &self,
        data: &Collection,
        period: Period,
        query: &str,
        convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
        display: Fiat,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let events: Vec<Event> = tools::events(&data.gifts, period, convert)
            .into_iter()
            .filter(|event| {
                query.is_empty()
                    || event.name().to_lowercase().contains(query)
                    || event.occasion.label().to_lowercase().contains(query)
            })
            .collect();
        if events.is_empty() {
            return ui::caption(t!("gifts.no_match"), cx).into_any_element();
        }
        let open = self.tools.gifts_view.event.clone();
        v_flex()
            .id("gifts-events")
            .test_support()
            .gap_1()
            .children(events.iter().enumerate().map(|(index, event)| {
                let key = event.key();
                let expanded = open.as_deref() == Some(key.as_str());
                self.event_row(index, event, key, expanded, data, display, hidden, cx)
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn event_row(
        &self,
        index: usize,
        event: &Event,
        key: String,
        expanded: bool,
        data: &Collection,
        display: Fiat,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let totals = &event.totals;
        let mut subtitle = vec![event.occasion.label().into_owned()];
        if totals.received_count > 0 {
            subtitle.push(t!("gifts.received_count", count = totals.received_count).into_owned());
            subtitle.push(
                t!(
                    "gifts.returned_count",
                    returned = event.returned,
                    count = totals.received_count
                )
                .into_owned(),
            );
        }
        if totals.given_count > 0 {
            subtitle.push(t!("gifts.given_count", count = totals.given_count).into_owned());
        }
        if totals.unvalued > 0 {
            subtitle.push(t!("gifts.unvalued", count = totals.unvalued).into_owned());
        }
        let detail = expanded.then(|| {
            v_flex()
                .id(SharedString::from(format!("gift-event-detail-{index}")))
                .test_support()
                .gap_1()
                .p_3()
                .ml_10()
                .rounded(px(8.))
                .bg(cx.theme().secondary)
                .children(event.gifts.iter().filter_map(|id| {
                    data.gifts
                        .iter()
                        .find(|gift| gift.id == *id)
                        .map(|gift| self.gift_line(gift, true, data, hidden, cx))
                }))
                .child(
                    h_flex().gap_2().pt_1().child(
                        Button::new(SharedString::from(format!("gift-event-add-{index}")))
                            .outline()
                            .small()
                            .icon(IconName::Plus)
                            .label(t!("gifts.add_to_event"))
                            .on_click({
                                let open = self.gift_opener(
                                    Preset {
                                        direction: data
                                            .gifts
                                            .iter()
                                            .find(|gift| event.gifts.first() == Some(&gift.id))
                                            .map(|gift| gift.value.direction),
                                        date: Some(event.date),
                                        contact: None,
                                        occasion: Some(event.occasion),
                                        title: event.title.clone(),
                                    },
                                    cx,
                                );
                                move |_, window, cx| open(window, cx)
                            }),
                    ),
                )
        });
        let amount = |direction: Direction, value: Decimal, count: usize| {
            (count > 0).then(|| {
                v_flex()
                    .w(px(120.))
                    .child(ui::caption(direction.label(), cx).text_right())
                    .child(ui::number(ui::money(value, display, hidden)))
            })
        };
        v_flex()
            .id(SharedString::from(format!("gift-event-{index}")))
            .test_support()
            .child(
                h_flex()
                    .id(SharedString::from(format!("gift-event-row-{index}")))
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
                        this.tools.gifts_view.event =
                            if expanded { None } else { Some(key.clone()) };
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(88.))
                            .flex_shrink_0()
                            .text_sm()
                            .text_color(muted)
                            .child(event.date.to_string()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(event.name()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(subtitle.join(" · ")),
                            ),
                    )
                    .children(amount(
                        Direction::Received,
                        totals.received,
                        totals.received_count,
                    ))
                    .children(amount(Direction::Given, totals.given, totals.given_count)),
            )
            .children(detail)
            .into_any_element()
    }

    /// 明细：全部往来，最近的在前。
    fn gift_records(
        &self,
        data: &Collection,
        period: Period,
        query: &str,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let only = self.tools.gifts_view.only;
        let mut rows: Vec<&Stored<Gift>> = data
            .gifts
            .iter()
            .filter(|gift| period.contains(gift.value.date))
            .filter(|gift| match only {
                Only::All => true,
                Only::Received => gift.value.direction == Direction::Received,
                Only::Given => gift.value.direction == Direction::Given,
            })
            .filter(|gift| query.is_empty() || matches(&gift.value, data, query))
            .collect();
        rows.sort_by_key(|gift| std::cmp::Reverse((gift.value.date, gift.id)));
        if rows.is_empty() {
            return ui::caption(t!("gifts.no_match"), cx).into_any_element();
        }
        v_flex()
            .id("gifts-records")
            .test_support()
            .gap_1()
            .children(
                rows.into_iter()
                    .map(|gift| self.gift_line(gift, true, data, hidden, cx)),
            )
            .into_any_element()
    }

    /// 一笔往来：日期、收 / 送、人员和事项、礼、菜单。
    fn gift_line(
        &self,
        stored: &Stored<Gift>,
        show_contact: bool,
        data: &Collection,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = stored.id;
        let gift = &stored.value;
        let muted = cx.theme().muted_foreground;
        let name = data
            .contact(gift.contact)
            .map(|contact| contact.name.clone())
            .unwrap_or_default();
        let shell = cx.weak_entity();
        let mut actions = vec![{
            let (shell, target) = (shell.clone(), stored.clone());
            MenuAction::new(t!("common.edit"), move |window, cx| {
                let target = target.clone();
                shell
                    .update(cx, |this, cx| {
                        this.open_gift_form(Some(target), Preset::default(), window, cx)
                    })
                    .ok();
            })
        }];
        if gift.direction == Direction::Received {
            actions.push(MenuAction::new(
                t!("gifts.return"),
                self.gift_opener(
                    Preset {
                        direction: Some(Direction::Given),
                        contact: Some(name.clone()),
                        ..Preset::default()
                    },
                    cx,
                ),
            ));
        }
        {
            let name = name.clone();
            let date = gift.date;
            actions.push(
                MenuAction::new(t!("common.delete"), move |window, cx| {
                    confirm_delete(
                        t!("gifts.delete_title", name = name, date = date).into_owned(),
                        t!("tools.delete_description"),
                        window,
                        cx,
                        move |window, cx| {
                            let result = ToolsModel::global(cx)
                                .update(cx, |model, cx| model.delete_gift(id, cx));
                            report(result, window, cx);
                        },
                    );
                })
                .danger(),
            );
        }
        let title = if show_contact {
            name
        } else {
            gift.event_name()
        };
        let mut subtitle = Vec::new();
        if show_contact {
            subtitle.push(gift.event_name());
        } else if gift.title.is_some() {
            subtitle.push(gift.occasion.label().into_owned());
        }
        if gift.direction == Direction::Received {
            subtitle.push(if tools::returned(gift, &data.gifts) {
                t!("gifts.returned").into_owned()
            } else {
                t!("gifts.not_returned").into_owned()
            });
        }
        if let Some(note) = &gift.note {
            subtitle.push(note.clone());
        }
        h_flex()
            .id(SharedString::from(format!("gift-{id}")))
            .test_support()
            .gap_3()
            .px_2()
            .py_1()
            .items_center()
            .rounded(px(8.))
            .child(
                div()
                    .w(px(88.))
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(muted)
                    .child(gift.date.to_string()),
            )
            .child(direction_tag(gift.direction, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().child(title))
                    .when(!subtitle.is_empty(), |column| {
                        column.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(subtitle.join(" · ")),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(200.))
                    .child(ui::number(present_text(&gift.present, hidden))),
            )
            .child(row_menu(
                SharedString::from(format!("gift-menu-{id}")),
                t!("gifts.actions"),
                actions,
            ))
            .into_any_element()
    }
}

/// 搜索：人员、事项说明、物品名称、备注。
fn matches(gift: &Gift, data: &Collection, query: &str) -> bool {
    let contains = |text: &str| text.to_lowercase().contains(query);
    data.contact(gift.contact)
        .is_some_and(|contact| contains(&contact.name))
        || contains(&gift.event_name())
        || contains(&gift.occasion.label())
        || matches!(&gift.present, Present::Goods { name, .. } if contains(name))
        || gift.note.as_deref().is_some_and(contains)
}
