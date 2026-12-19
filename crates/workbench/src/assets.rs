use rust_i18n::t;
use std::collections::{BTreeMap, HashSet};

use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    chart::AreaChart,
    checkbox::Checkbox,
    h_flex,
    input::Input,
    progress::Progress,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, div, prelude::FluentBuilder as _, px, rems,
};
use ledger::{Account, Fiat, Holding, Snapshot};
use market::PriceBook;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use valuation::{Basis, Valuation};

use crate::ui::AssetClass;
use crate::{format, shell::Shell, ui};

const CONTEXT: &str = "Assets";

gpui_kit::actions!(
    asset_table,
    [
        SelectNext,
        SelectPrevious,
        CollapseGroup,
        ExpandGroup,
        OpenSelection,
        SearchAssets
    ]
);

pub(crate) fn install(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some(CONTEXT)),
        KeyBinding::new("up", SelectPrevious, Some(CONTEXT)),
        KeyBinding::new("left", CollapseGroup, Some(CONTEXT)),
        KeyBinding::new("right", ExpandGroup, Some(CONTEXT)),
        KeyBinding::new("enter", OpenSelection, Some(CONTEXT)),
        KeyBinding::new(
            crate::shortcut!("f"),
            SearchAssets,
            Some(crate::actions::CONTEXT),
        ),
    ]);
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Group {
    Class(AssetClass),
    Account(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Selection {
    Group(Group),
    Holding(String),
}

pub(crate) struct AssetsState {
    by_account: bool,
    filter: Option<AssetClass>,
    collapsed: HashSet<Group>,
    selected: Option<Selection>,
    detail: Option<Selection>,
    hide_small: bool,
    reveal_selection: bool,
    all_records: bool,
    gold_scenario: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl AssetsState {
    pub(crate) fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            by_account: false,
            filter: None,
            collapsed: HashSet::new(),
            selected: None,
            detail: None,
            hide_small: false,
            reveal_selection: false,
            all_records: false,
            gold_scenario: false,
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.focus.focus(window, cx);
    }
}

struct Row<'a> {
    key: String,
    account: &'a str,
    name: &'a str,
    holding: &'a Holding,
    value: Option<Decimal>,
    source: valuation::Source,
}

fn rows<'a>(snapshot: &'a Snapshot, values: &'a Valuation) -> Vec<Row<'a>> {
    let mut occurrences = BTreeMap::new();
    snapshot
        .positions()
        .iter()
        .zip(values.positions())
        .map(|(position, value)| {
            let holding = position.holding();
            let key = (position.account(), ledger::identity(holding));
            let occurrence = occurrences.entry(key.clone()).or_insert(0usize);
            *occurrence += 1;
            Row {
                key: format!("{}:{}:{}", key.0, key.1, occurrence),
                account: position.account(),
                name: value.label(),
                holding,
                value: value.value(),
                source: value.source(),
            }
        })
        .collect()
}

/// 最新一期里的定期存单，键同资产页的行键。
pub(crate) fn term_dues(snapshot: &Snapshot) -> Vec<tools::TermDue> {
    let mut occurrences = BTreeMap::new();
    snapshot
        .positions()
        .iter()
        .filter_map(|position| {
            let holding = position.holding();
            let key = (position.account(), ledger::identity(holding));
            let occurrence = occurrences.entry(key.clone()).or_insert(0usize);
            *occurrence += 1;
            let Holding::TermDeposit(term) = holding else {
                return None;
            };
            Some(tools::TermDue {
                key: format!("{}:{}:{}", key.0, key.1, occurrence),
                name: term.name().to_owned(),
                amount: term.amount(),
                currency: term.currency(),
                maturity: term.maturity_date(),
            })
        })
        .collect()
}

fn quote_code(holding: &Holding) -> Option<&str> {
    match holding {
        Holding::Stock(stock) => Some(stock.symbol().code()),
        Holding::Fund(fund) => Some(fund.code()),
        Holding::Crypto(coin) if coin.asset() != ledger::Crypto::Usdg => Some(coin.asset().code()),
        Holding::Gold(_) | Holding::GoldBar(_) => Some("GOLD"),
        _ => None,
    }
}

fn quote_instrument(holding: &Holding) -> Option<market::Instrument> {
    match holding {
        Holding::Stock(stock) => Some(market::Instrument::Stock(stock.symbol().clone())),
        Holding::Crypto(coin) => Some(market::Instrument::CryptoInUsd(coin.asset())),
        Holding::Gold(_) | Holding::GoldBar(_) => Some(market::Instrument::GoldInUsd),
        _ => None,
    }
}

fn daily_change(holding: &Holding, book: &PriceBook) -> Option<Decimal> {
    book.change_percent(&quote_instrument(holding)?.yahoo_symbol()?)
}

pub(crate) fn quantity(holding: &Holding) -> String {
    let number = format::group_digits(&ledger::primary_amount(holding).normalize().to_string());
    match holding {
        Holding::Fiat(balance) => format!("{number} {}", balance.currency().code()),
        Holding::Crypto(coin) => format!("{number} {}", coin.asset().code()),
        Holding::Gold(_) | Holding::GoldBar(_) => t!("unit.grams", number = number).into_owned(),
        Holding::Stock(_) => t!("unit.shares", number = number).into_owned(),
        Holding::Fund(_) => t!("unit.fund_units", number = number).into_owned(),
        Holding::TermDeposit(term) => format!("{number} {}", term.currency().code()),
    }
}

fn masked(value: impl FnOnce() -> String, hidden: bool) -> String {
    if hidden {
        format::HIDDEN.to_owned()
    } else {
        value()
    }
}

fn allocation_share(value: Option<Decimal>, total_assets: Decimal) -> String {
    value.filter(|_| total_assets > Decimal::ZERO).map_or_else(
        || "—".to_owned(),
        |value| format::percent(value / total_assets * Decimal::ONE_HUNDRED, false),
    )
}

fn allocation_share_cell(share: String, color: gpui_kit::Hsla) -> impl IntoElement {
    div()
        .id("asset-share")
        .test_support()
        .role(Role::Label)
        .aria_label(share.clone())
        .w_16()
        .text_right()
        .text_xs()
        .text_color(color)
        .child(share)
}

fn identified_amount(id: &'static str, value: String) -> impl IntoElement {
    ui::number(value.clone())
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(value)
}

fn asset_name(row: &Row<'_>) -> String {
    match row.holding {
        Holding::Fiat(balance) => match balance.currency() {
            Fiat::Cny => t!("currency.cny"),
            Fiat::Usd => t!("currency.usd"),
            Fiat::Hkd => t!("currency.hkd"),
            Fiat::Sgd => t!("currency.sgd"),
        }
        .into_owned(),
        _ => row.name.to_owned(),
    }
}

impl Shell {
    pub fn selected_account(&self) -> Option<&str> {
        match self.assets.selected.as_ref() {
            Some(Selection::Group(Group::Account(account))) => Some(account),
            _ => None,
        }
    }

    pub(crate) fn show_asset_account(
        &mut self,
        account: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_editing() {
            self.guard_unsaved(window, cx, move |this, window, cx| {
                this.editor = None;
                this.show_asset_account(account.clone(), window, cx);
            });
            return;
        }
        self.assets.by_account = true;
        self.assets.filter = None;
        let selection = Selection::Group(Group::Account(account));
        self.assets.detail = Some(selection.clone());
        self.assets.all_records = false;
        self.assets.selected = Some(selection);
        self.assets.reveal_selection = true;
        self.search.update(cx, |input, cx| input.clean(window, cx));
        self.navigate(crate::Destination::Assets, window, cx);
        cx.notify();
    }

    pub(crate) fn show_asset_quote(
        &mut self,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_editing() {
            let code = code.to_owned();
            self.guard_unsaved(window, cx, move |this, window, cx| {
                this.editor = None;
                this.show_asset_quote(&code, window, cx);
            });
            return;
        }
        let model = self.ledger.read(cx);
        let selected = model.ledger().latest().and_then(|snapshot| {
            let currency = self.preferences.read(cx).currency().fiat();
            let values = valuation::value_snapshot(
                snapshot,
                self.market.read(cx).book(),
                currency,
                Basis::SnapshotDate,
            );
            rows(snapshot, &values)
                .iter()
                .find(|row| quote_code(row.holding) == Some(code))
                .map(|row| (row.key.clone(), Group::Class(row.holding.into())))
        });
        if let Some((key, group)) = selected {
            self.assets.by_account = false;
            self.assets.filter = None;
            self.assets.collapsed.remove(&group);
            self.assets.hide_small = false;
            let selection = Selection::Holding(key);
            self.assets.detail = Some(selection.clone());
            self.assets.selected = Some(selection);
            self.assets.reveal_selection = true;
            self.search.update(cx, |input, cx| input.clean(window, cx));
        }
        self.navigate(crate::Destination::Assets, window, cx);
        cx.notify();
    }

    pub(crate) fn show_all_asset_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.assets.by_account = true;
        self.assets.filter = None;
        self.assets.detail = None;
        self.assets.selected = None;
        self.search.update(cx, |input, cx| input.clean(window, cx));
        self.navigate(crate::Destination::Assets, window, cx);
        cx.notify();
    }

    fn toggle_asset_detail(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.assets.detail = if self.assets.detail.as_ref() == Some(&selection) {
            None
        } else {
            Some(selection)
        };
        self.assets.all_records = false;
        self.assets.gold_scenario = false;
        cx.notify();
    }

    pub(crate) fn focus_asset_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.destination == crate::Destination::Assets {
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    pub(crate) fn assets_page(&self, cx: &Context<Self>) -> AnyElement {
        let model = self.ledger.read(cx);
        let ledger = model.ledger();
        let Some(snapshot) = ledger.latest() else {
            let shell = cx.weak_entity();
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(t!("assets.empty"))
                .child(
                    Button::new("empty-import")
                        .label(t!("palette.import_backup"))
                        .on_click(move |_, window, cx| {
                            shell
                                .update(cx, |this, cx| this.import_backup(window, cx))
                                .ok();
                        }),
                )
                .into_any_element();
        };
        let prefs = self.preferences.read(cx);
        let currency = prefs.currency().fiat();
        let hidden = prefs.amounts_hidden();
        let market_service = self.market.read(cx);
        let book = market_service.book();
        let values = valuation::value_snapshot(snapshot, book, currency, Basis::Latest);
        let recorded = valuation::value_snapshot(snapshot, book, currency, Basis::SnapshotDate);
        let previous = ledger.snapshots().iter().rev().nth(1).map(|snapshot| {
            valuation::value_snapshot(snapshot, book, currency, Basis::SnapshotDate)
        });
        let totals = valuation::class_totals(snapshot, &values);
        let accounts = valuation::account_totals(snapshot, &recorded, previous.as_ref());
        let rows = rows(snapshot, &values);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let by_account = self.assets.by_account;
        let filter = self.assets.filter;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let selected_color = cx.theme().list_active;
        let total_assets = values.assets();
        let threshold = valuation::convert(
            book,
            snapshot.date(),
            Basis::Latest,
            Decimal::ONE,
            Fiat::Cny,
            currency,
        );
        let groups = self.asset_groups(ledger.accounts(), &rows, &query, threshold);
        let selected = self.assets.selected.clone();
        let mut visible = Vec::new();
        let mut parents = BTreeMap::new();
        let mut scroll_indices = Vec::new();
        let mut list = Vec::new();

        for (group, entries) in groups {
            let (id, label, value, color, change) = match &group {
                Group::Class(class) => (
                    format!("asset-group-{}", class.key()),
                    ui::asset_class_label(*class).to_string(),
                    totals.get(class).copied().unwrap_or_default(),
                    Some(ui::asset_class_color(*class, cx)),
                    None,
                ),
                Group::Account(account) => (
                    format!("asset-account-{account}"),
                    account.clone(),
                    values.account_value(account),
                    None,
                    accounts.get(account).and_then(|account| account.change),
                ),
            };
            let group_selection = Selection::Group(group.clone());
            let group_selected = selected.as_ref() == Some(&group_selection);
            scroll_indices.push(list.len());
            visible.push(group_selection.clone());
            let expanded = !self.assets.collapsed.contains(&group) || !query.is_empty();
            let fold_group = group.clone();
            let select_group = group.clone();
            let shown_value = ui::money(value, currency, hidden);
            let share = allocation_share(Some(value), total_assets);
            list.push(
                h_flex()
                    .id(SharedString::from(id))
                    .test_support()
                    .role(Role::Row)
                    .aria_label(label.clone())
                    .px_3()
                    .gap_3()
                    .min_h_8()
                    .border_b_1()
                    .border_color(border)
                    .text_sm()
                    .when(group_selected, |row| row.bg(selected_color))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                Button::new("asset-toggle-group")
                                    .ghost()
                                    .xsmall()
                                    .icon(if expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .accessibility_label(if expanded {
                                        t!("common.collapse")
                                    } else {
                                        t!("common.expand")
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.assets.selected =
                                            Some(Selection::Group(fold_group.clone()));
                                        this.set_asset_expanded(fold_group.clone(), !expanded, cx);
                                        this.assets.focus(window, cx);
                                        cx.stop_propagation();
                                    })),
                            )
                            .when_some(color, |row, color| {
                                row.child(div().size_2().rounded_full().bg(color))
                            })
                            .when_some(
                                match &group {
                                    Group::Account(name) => ledger.account(name),
                                    Group::Class(_) => None,
                                },
                                |row, account| row.child(ui::account_avatar(account, cx).size_6()),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .when_some(change, |row, (delta, percent)| {
                                row.child(
                                    ui::change(delta, percent, currency, hidden, cx).text_xs(),
                                )
                            })
                            .when_some(
                                match &group {
                                    Group::Account(name) => {
                                        ledger.account(name).map(|account| account.kind().label())
                                    }
                                    Group::Class(_) => None,
                                },
                                |row, kind| row.child(ui::caption(kind, cx)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(142.))
                            .flex_shrink_0()
                            .text_right()
                            .child(ui::number(shown_value)),
                    )
                    .child(
                        h_flex()
                            .w(px(128.))
                            .flex_shrink_0()
                            .justify_end()
                            .child(allocation_share_cell(share, muted)),
                    )
                    .child(div().w(px(135.)).flex_shrink_0())
                    .child(div().w(px(72.)).flex_shrink_0())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let selection = Selection::Group(select_group.clone());
                        this.assets.selected = Some(selection.clone());
                        if matches!(select_group, Group::Account(_)) {
                            this.toggle_asset_detail(selection, cx);
                        }
                        this.assets.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if expanded
                && self.assets.detail.as_ref() == Some(&group_selection)
                && let Group::Account(name) = &group
                && let Some(account) = ledger.account(name)
            {
                list.push(
                    ui::card(cx)
                        .gap_2()
                        .id(SharedString::from(format!("asset-detail-account-{name}")))
                        .test_support()
                        .child(self.account_detail(account, currency, hidden, cx))
                        .into_any_element(),
                );
            }
            if !expanded {
                continue;
            }
            for entry in entries {
                let key = entry.key.clone();
                scroll_indices.push(list.len());
                visible.push(Selection::Holding(key.clone()));
                parents.insert(key.clone(), group.clone());
                let active = selected.as_ref() == Some(&Selection::Holding(key.clone()));
                let expanded =
                    self.assets.detail.as_ref() == Some(&Selection::Holding(key.clone()));
                let name = asset_name(entry);
                let subtitle = match entry.holding {
                    Holding::Stock(stock) => {
                        format!("{} · {}", stock.symbol().market().label(), entry.account)
                    }
                    _ => entry.account.to_owned(),
                };
                let amount = entry
                    .value
                    .map_or("—".to_owned(), |value| ui::money(value, currency, hidden));
                let prices = match entry.holding {
                    Holding::TermDeposit(term) => ui::two_line(
                        ui::number(
                            term.apr()
                                .map_or("—".to_owned(), |rate| format::percent(rate, false)),
                        ),
                        t!("assets.interest_rate"),
                        cx,
                    ),
                    Holding::Fiat(balance) if balance.currency() != currency => ui::two_line(
                        ui::price(
                            valuation::convert(
                                book,
                                snapshot.date(),
                                Basis::Latest,
                                Decimal::ONE,
                                balance.currency(),
                                currency,
                            ),
                            None,
                            hidden,
                        ),
                        t!("assets.exchange_rate"),
                        cx,
                    ),
                    holding => valuation::unit_prices(holding, book, snapshot.date(), currency)
                        .map_or_else(
                            || ui::number("—"),
                            |(trading, last, cost)| {
                                // 行情簿以雅虎代码为键。
                                // 第一个价格来源就是这项持仓自己的价格（股票、币、金价）。
                                let flash = market::instruments_for(holding)
                                    .first()
                                    .and_then(market::Instrument::yahoo_symbol)
                                    .and_then(|symbol| market_service.price_flash(&symbol));
                                ui::two_line_elements(
                                    ui::flash_price(
                                        ui::price(last, Some(trading), hidden),
                                        flash.filter(|_| !hidden),
                                        cx,
                                    ),
                                    ui::caption(
                                        masked(
                                            || cost.map_or("—".to_owned(), ui::price_text),
                                            hidden,
                                        ),
                                        cx,
                                    )
                                    .font_features(ui::tabular_numbers())
                                    .text_right(),
                                )
                            },
                        ),
                };
                let profit =
                    valuation::position_holding_pnl(entry.holding, book, currency, snapshot.date());
                let profit_cell = match entry.holding {
                    Holding::TermDeposit(term) => {
                        // 收益按开始日和年化算：上行到今天已产生的，下行持有到期的。
                        let in_display = |value: Decimal| {
                            valuation::convert(
                                book,
                                snapshot.date(),
                                Basis::Latest,
                                value,
                                term.currency(),
                                currency,
                            )
                        };
                        let earned = term
                            .interest_until(Local::now().date_naive())
                            .and_then(in_display);
                        let total = term.expected_return().and_then(in_display);
                        match (earned, total) {
                            (Some(earned), Some(total)) => ui::two_line(
                                ui::change(earned, None, currency, hidden, cx),
                                masked(
                                    || {
                                        t!(
                                            "assets.term.at_maturity",
                                            amount = ui::money(total, currency, false)
                                        )
                                        .into_owned()
                                    },
                                    hidden,
                                ),
                                cx,
                            ),
                            _ => ui::two_line(
                                ui::number("—"),
                                if term.apr().is_none() {
                                    t!("assets.term.no_apr")
                                } else {
                                    t!("assets.term.no_start")
                                },
                                cx,
                            ),
                        }
                    }
                    _ if profit.count > 0 => ui::two_line_elements(
                        ui::change(profit.amount, None, currency, hidden, cx),
                        profit.percent.map_or_else(
                            || ui::caption("—", cx),
                            |percent| ui::change_percent(percent, cx).text_xs(),
                        ),
                    ),
                    _ => ui::number("—"),
                };
                let link_key = key.clone();
                list.push(
                    h_flex()
                        .id(SharedString::from(format!("asset-row-{key}")))
                        .test_support()
                        .role(Role::Row)
                        .aria_label(name.clone())
                        .aria_expanded(expanded)
                        .px_3()
                        .gap_3()
                        .h(px(42.))
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(border)
                        .when(active || expanded, |row| row.bg(selected_color))
                        .hover(|row| row.bg(cx.theme().list_hover))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .child(
                                    ui::holding_avatar(
                                        entry.holding,
                                        ledger.account(entry.account),
                                        cx,
                                    )
                                    .size_6(),
                                )
                                .child(ui::asset_title(name, ui::caption(subtitle, cx).truncate())),
                        )
                        .child(div().w(px(142.)).flex_shrink_0().child(ui::two_line(
                            identified_amount("asset-row-value", amount),
                            masked(|| quantity(entry.holding), hidden),
                            cx,
                        )))
                        .child(div().w(px(128.)).flex_shrink_0().child(prices))
                        .child(div().w(px(135.)).flex_shrink_0().child(profit_cell))
                        .child(div().w(px(72.)).flex_shrink_0().children(
                            daily_change(entry.holding, book).map(|p| ui::change_pill(Some(p), cx)),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let selection = Selection::Holding(link_key.clone());
                            this.assets.selected = Some(selection.clone());
                            this.toggle_asset_detail(selection, cx);
                            this.assets.focus(window, cx);
                        }))
                        .into_any_element(),
                );
                if expanded {
                    list.push(
                        ui::card(cx)
                            .gap_2()
                            .id(SharedString::from(format!("asset-detail-{key}")))
                            .test_support()
                            .child(self.holding_detail(entry, snapshot, &values, book, hidden, cx))
                            .into_any_element(),
                    );
                }
            }
        }

        let visible: Vec<_> = visible.into_iter().zip(scroll_indices).collect();
        let reveal = self
            .assets
            .reveal_selection
            .then(|| {
                visible
                    .iter()
                    .find(|(item, _)| selected.as_ref() == Some(item))
                    .map(|(_, index)| *index)
            })
            .flatten();
        let up = visible.clone();
        let down = visible;
        let left = parents.clone();
        let right = parents;
        let header = h_flex()
            .px_3()
            .gap_3()
            .h_8()
            .text_xs()
            .text_color(muted)
            .border_b_1()
            .border_color(border)
            .child(div().flex_1().child(t!("assets.column.name")))
            .child(
                div()
                    .w(px(142.))
                    .text_right()
                    .child(t!("assets.column.value")),
            )
            .child(
                div()
                    .w(px(128.))
                    .text_right()
                    .child(t!("assets.column.price")),
            )
            .child(
                div()
                    .w(px(135.))
                    .text_right()
                    .child(t!("assets.column.pnl")),
            )
            .child(div().w(px(72.)).text_right().child(t!("overview.today")));

        let pnl_card = |id, label, pnl: valuation::Pnl, caption| {
            ui::card(cx)
                .flex_1()
                .min_w_0()
                .gap_2()
                .id(id)
                .test_support()
                .child(h_flex().h_6().child(ui::caption(label, cx)))
                .child(ui::fade_price(
                    ui::pnl_title(pnl, currency, hidden, cx),
                    self.market.read(cx).price_fade(),
                ))
                .child(ui::caption(caption, cx))
        };
        let summary = h_flex()
            .gap_4()
            .items_stretch()
            .child(
                ui::card(cx)
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .id("assets-card-total")
                    .test_support()
                    .child(
                        h_flex()
                            .gap_2()
                            .h_6()
                            .justify_between()
                            .child(ui::caption(t!("allocation.total_assets"), cx))
                            // 各期总资产的走势，和总览一致；隐私模式下不画。
                            .when(!hidden, |row| {
                                let history = crate::valuations::history(cx);
                                let assets: Vec<Decimal> =
                                    history.points.iter().map(|point| point.assets).collect();
                                row.child(ui::sparkline("assets-card-total-spark", &assets, cx))
                            }),
                    )
                    .child(ui::fade_price(
                        ui::title_amount(ui::money(values.assets(), currency, hidden), cx),
                        self.market.read(cx).price_fade(),
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(ui::caption(
                                t!(
                                    "assets.liabilities",
                                    amount = ui::money(values.liabilities(), currency, hidden)
                                ),
                                cx,
                            ))
                            .when(values.missing() > 0, |row| {
                                row.child(ui::caption(
                                    t!("assets.unvalued", count = values.missing()),
                                    cx,
                                ))
                            }),
                    ),
            )
            .child(pnl_card(
                "assets-card-holding-pnl",
                t!("assets.column.pnl"),
                valuation::holding_pnl(snapshot, book, currency),
                t!("assets.holding_pnl.scope"),
            ))
            .child(pnl_card(
                "assets-card-today-pnl",
                t!("assets.today_pnl"),
                valuation::today_pnl(snapshot, book, currency),
                t!("assets.today_pnl.scope"),
            ));
        let filters = [
            ("asset-filter-all", t!("range.all"), None),
            (
                "asset-filter-cash",
                t!("asset_class.cash"),
                Some(AssetClass::Cash),
            ),
            (
                "asset-filter-term",
                t!("asset_class.term"),
                Some(AssetClass::Term),
            ),
            (
                "asset-filter-stock",
                t!("asset_class.stock"),
                Some(AssetClass::Stock),
            ),
            (
                "asset-filter-fund",
                t!("asset_class.fund"),
                Some(AssetClass::Fund),
            ),
            (
                "asset-filter-crypto",
                t!("asset_class.crypto"),
                Some(AssetClass::Crypto),
            ),
            (
                "asset-filter-gold",
                t!("asset_class.gold"),
                Some(AssetClass::Gold),
            ),
            (
                "asset-filter-liability",
                t!("asset_class.liability"),
                Some(AssetClass::Liability),
            ),
        ];
        let table = v_flex()
            .id("assets-table")
            .track_focus(&self.assets.focus)
            .key_context(CONTEXT)
            .size_full()
            .min_w_0()
            .on_action(
                cx.listener(move |this, _: &SelectNext, _, cx| this.step_assets(&down, 1, cx)),
            )
            .on_action(
                cx.listener(move |this, _: &SelectPrevious, _, cx| this.step_assets(&up, -1, cx)),
            )
            .on_action(cx.listener(move |this, _: &CollapseGroup, _, cx| {
                this.fold_asset_selection(&left, false, cx)
            }))
            .on_action(cx.listener(move |this, _: &ExpandGroup, _, cx| {
                this.fold_asset_selection(&right, true, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenSelection, _, cx| {
                if let Some(selection) = this.assets.selected.clone() {
                    this.toggle_asset_detail(selection, cx);
                }
            }))
            .child(summary)
            .child(
                h_flex()
                    .p_2()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        ui::range_chips(
                            "asset-filters",
                            filters.clone().map(|(id, label, class)| {
                                ui::Toggle::new(id).label(label).checked(filter == class)
                            }),
                        )
                        .on_click(cx.listener(
                            move |this, checked: &Vec<bool>, _, cx| {
                                if let Some(index) = checked.iter().position(|on| *on) {
                                    this.assets.filter = filters[index].2;
                                    this.assets.detail = None;
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .child(
                        ui::segmented("asset-grouping")
                            .children([
                                ui::Toggle::new("asset-by-class")
                                    .label(t!("assets.group.class"))
                                    .checked(!by_account),
                                ui::Toggle::new("asset-by-account")
                                    .label(t!("assets.group.account"))
                                    .checked(by_account),
                            ])
                            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                                if let Some(index) = checked.iter().position(|on| *on) {
                                    this.assets.by_account = index == 1;
                                    this.assets.filter = None;
                                    this.assets.detail = None;
                                    this.assets
                                        .scroll
                                        .set_offset(gpui_kit::point(px(0.), px(0.)));
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        div().flex_1().min_w(rems(9.)).child(
                            Input::new(&self.search)
                                .id("asset-search")
                                .prefix(IconName::Search),
                        ),
                    )
                    .child(
                        Checkbox::new("asset-hide-small")
                            .label(SharedString::from(t!("assets.hide_small")))
                            .checked(self.assets.hide_small)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.assets.hide_small = *on;
                                this.assets.detail = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(header)
            .child(
                v_flex()
                    .on_children_prepainted({
                        let shell = cx.weak_entity();
                        move |_, window, cx| {
                            if let Some(index) = reveal {
                                let shell = shell.clone();
                                window.defer(cx, move |_, cx| {
                                    shell
                                        .update(cx, |this, cx| {
                                            if this.assets.reveal_selection {
                                                this.assets.reveal_selection = false;
                                                this.assets.scroll.scroll_to_item(index);
                                                cx.notify();
                                            }
                                        })
                                        .ok();
                                });
                            }
                        }
                    })
                    .id("asset-scroll")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.assets.scroll)
                    .children(list),
            );

        div()
            .id("assets")
            .test_support()
            .size_full()
            .p_4()
            .child(table)
            .into_any_element()
    }

    fn asset_groups<'a>(
        &self,
        accounts: &[Account],
        rows: &'a [Row<'a>],
        query: &str,
        threshold: Option<Decimal>,
    ) -> BTreeMap<Group, Vec<&'a Row<'a>>> {
        let mut groups: BTreeMap<Group, Vec<&Row>> = BTreeMap::new();
        if self.assets.by_account && query.is_empty() && self.assets.filter.is_none() {
            for account in accounts {
                groups
                    .entry(Group::Account(account.name().to_owned()))
                    .or_default();
            }
        }
        for row in rows {
            if self.assets.hide_small
                && row
                    .value
                    .zip(threshold)
                    .is_some_and(|(value, threshold)| value.abs() < threshold)
            {
                continue;
            }
            let class = AssetClass::from(row.holding);
            if self.assets.filter.is_some_and(|filter| filter != class) {
                continue;
            }
            if !query.is_empty()
                && ![
                    row.name,
                    &asset_name(row),
                    row.account,
                    quote_code(row.holding).unwrap_or_default(),
                    &ui::asset_class_label(class),
                ]
                .iter()
                .any(|value| value.to_lowercase().contains(query))
            {
                continue;
            }
            let group = if self.assets.by_account {
                Group::Account(row.account.to_owned())
            } else {
                Group::Class(class)
            };
            groups.entry(group).or_default().push(row);
        }
        groups
    }

    /// 从通知跳来：展开这张定期存单所在的分组并选中它。
    pub(crate) fn reveal_term(&mut self, key: String, cx: &mut Context<Self>) {
        self.assets.collapsed.clear();
        self.assets.filter = None;
        self.assets.selected = Some(Selection::Holding(key.clone()));
        self.assets.detail = Some(Selection::Holding(key));
        self.assets.reveal_selection = true;
        cx.notify();
    }

    fn set_asset_expanded(&mut self, group: Group, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            self.assets.collapsed.remove(&group);
        } else {
            self.assets.collapsed.insert(group);
        }
        cx.notify();
    }

    fn fold_asset_selection(
        &mut self,
        parents: &BTreeMap<String, Group>,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        let group = match self.assets.selected.as_ref() {
            Some(Selection::Group(group)) => Some(group.clone()),
            Some(Selection::Holding(key)) => parents.get(key).cloned(),
            _ => None,
        };
        if let Some(group) = group {
            if !expanded {
                self.assets.selected = Some(Selection::Group(group.clone()));
            }
            self.set_asset_expanded(group, expanded, cx);
        }
    }

    fn step_assets(
        &mut self,
        visible: &[(Selection, usize)],
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        if visible.is_empty() {
            return;
        }
        let index = self
            .assets
            .selected
            .as_ref()
            .and_then(|selected| visible.iter().position(|(item, _)| item == selected))
            .map_or(0, |index| {
                index.saturating_add_signed(delta).min(visible.len() - 1)
            });
        self.assets.selected = Some(visible[index].0.clone());
        self.assets.scroll.scroll_to_item(visible[index].1);
        self.assets.all_records = false;
        cx.notify();
    }

    fn account_detail(
        &self,
        account: &Account,
        currency: Fiat,
        hidden: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let name = account.name();
        let records: Vec<_> = crate::valuations::history(cx)
            .valuations
            .iter()
            .map(|valuation| (valuation.date(), valuation.account_value(name)))
            .collect();
        let latest = records.last().map_or(Decimal::ZERO, |(_, value)| *value);
        let count = if self.assets.all_records {
            records.len()
        } else {
            6
        };
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::account_avatar(account, cx))
                    .child(div().text_lg().child(name.to_owned())),
            )
            .child(div().text_sm().text_color(muted).child(format!(
                "{} · {}",
                account.kind().label(),
                account.region().label()
            )))
            .child(identified_amount(
                "asset-detail-value",
                ui::money(latest, currency, hidden),
            ))
            .when(records.len() > 1, |panel| {
                panel.child(
                    div().h_24().child(
                        AreaChart::new(records.clone())
                            .id("asset-account-trend")
                            .x(|(date, _)| SharedString::from(date.format("%m-%d").to_string()))
                            .y(|(_, value)| value.to_f64().unwrap_or_default())
                            .stroke(cx.theme().chart_1)
                            .linear()
                            .interactive(!hidden)
                            .tooltip_value(move |(_, value), _, _| {
                                ui::money(*value, currency, hidden).into()
                            }),
                    ),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("assets.history")),
            )
            .children(records.iter().rev().take(count).map(|(date, value)| {
                h_flex()
                    .gap_2()
                    .justify_between()
                    .text_sm()
                    .child(date.to_string())
                    .child(ui::money(*value, currency, hidden))
            }))
            .when(records.len() > 6, |panel| {
                panel.child(
                    Button::new("asset-account-all")
                        .h_8()
                        .px_3()
                        .rounded_lg()
                        .ghost()
                        .label(if self.assets.all_records {
                            t!("assets.history.recent")
                        } else {
                            t!("range.all")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.assets.all_records = !this.assets.all_records;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn holding_detail(
        &self,
        row: &Row<'_>,
        snapshot: &Snapshot,
        values: &Valuation,
        book: &PriceBook,
        hidden: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let currency = values.currency();
        let money = |amount| ui::money(amount, currency, hidden);
        let mut panel = v_flex().gap_3().child(
            h_flex()
                .justify_between()
                .child(ui::caption(row.account.to_owned(), cx))
                .child(identified_amount(
                    "asset-detail-value",
                    row.value.map_or("—".to_owned(), money),
                )),
        );
        if row.source == valuation::Source::Cost {
            panel = panel.child(ui::info_tip(
                "asset-cost-estimate",
                t!("assets.cost_estimate"),
            ));
        }
        let market_symbol =
            quote_instrument(row.holding).and_then(|instrument| instrument.yahoo_symbol());
        let details = match row.holding {
            Holding::Stock(_) | Holding::Crypto(_) => v_flex(),
            Holding::Fund(fund) => {
                let history = self
                    .ledger
                    .read(cx)
                    .ledger()
                    .snapshots()
                    .iter()
                    .filter_map(|snapshot| {
                        snapshot
                            .holdings_of(row.account)
                            .find_map(|holding| match holding {
                                Holding::Fund(old) if old.code() == fund.code() => {
                                    Some((old.nav_date().unwrap_or(snapshot.date()), old.nav()))
                                }
                                _ => None,
                            })
                    })
                    .collect::<Vec<_>>();
                let cost = fund.total_cost();
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(ui::stat(
                                t!("assets.fund.nav"),
                                masked(|| fund.nav().normalize().to_string(), hidden),
                                cx,
                            ))
                            .child(ui::info_tip(
                                "asset-fund-nav",
                                fund.nav_date().map_or_else(
                                    || t!("assets.fund.nav_from_record"),
                                    |date| t!("assets.fund.nav_date", date = date),
                                ),
                            )),
                    )
                    .when_some(
                        cost.filter(|_| fund.units() > Decimal::ZERO),
                        |panel, cost| {
                            panel
                                .child(ui::stat(
                                    t!("assets.average_price"),
                                    ui::money(cost / fund.units(), Fiat::Cny, hidden),
                                    cx,
                                ))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .text_sm()
                                        .child(t!("assets.unrealized"))
                                        .child(ui::change(
                                            fund.value() - cost,
                                            None,
                                            Fiat::Cny,
                                            hidden,
                                            cx,
                                        )),
                                )
                        },
                    )
                    .when(history.len() > 1, |panel| {
                        panel.child(asset_mini_chart(history, hidden, cx))
                    })
            }
            Holding::TermDeposit(term) => {
                let today = Local::now().date_naive();
                let left = (term.maturity_date() - today).num_days();
                let cash = |amount| ui::money(amount, term.currency(), hidden);
                v_flex()
                    .gap_2()
                    .child(ui::stat(
                        t!("assets.term.principal"),
                        cash(term.amount()),
                        cx,
                    ))
                    .when_some(term.apr(), |panel, apr| {
                        panel.child(ui::stat(
                            t!("assets.term.apr"),
                            format::percent(apr, false),
                            cx,
                        ))
                    })
                    .when_some(term.start_date(), |panel, begin| {
                        let length = (term.maturity_date() - begin).num_days().max(1);
                        let elapsed = (today - begin).num_days().clamp(0, length);
                        panel
                            .child(ui::stat(t!("assets.term.start"), begin.to_string(), cx))
                            .child(
                                Progress::new("asset-term-progress")
                                    .value(elapsed as f32 / length as f32 * 100.0),
                            )
                    })
                    .child(ui::stat(
                        t!("assets.term.maturity"),
                        term.maturity_date().to_string(),
                        cx,
                    ))
                    .child(ui::stat(
                        t!("assets.term.days_left"),
                        t!("common.days", count = left.max(0)),
                        cx,
                    ))
                    .when_some(term.expected_return(), |panel, value| {
                        panel.child(ui::stat(t!("assets.term.interest"), cash(value), cx))
                    })
            }
            Holding::Gold(_) | Holding::GoldBar(_) => {
                let summary = valuation::gold_summary(snapshot, book, currency);
                let typed = self
                    .gold_price
                    .read(cx)
                    .value()
                    .parse::<Decimal>()
                    .ok()
                    .filter(|v| *v > Decimal::ZERO);
                let scenario = typed.and_then(|price| {
                    valuation::scenario_value(
                        ledger::primary_amount(row.holding),
                        price,
                        book,
                        snapshot.date(),
                        currency,
                    )
                });
                v_flex()
                    .gap_2()
                    .when_some(
                        summary
                            .value
                            .filter(|_| summary.total_grams > Decimal::ZERO),
                        |panel, value| {
                            panel.child(ui::stat(
                                t!("assets.gold.per_gram"),
                                money(value / summary.total_grams),
                                cx,
                            ))
                        },
                    )
                    .child(
                        Button::new("gold-scenario")
                            .ghost()
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("assets.gold.scenario"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.assets.gold_scenario = !this.assets.gold_scenario;
                                cx.notify();
                            })),
                    )
                    .when(self.assets.gold_scenario, |panel| {
                        panel
                            .child(ui::stat(
                                t!("assets.gold.estimate"),
                                scenario.map_or("—".to_owned(), money),
                                cx,
                            ))
                            .when(!hidden, |panel| {
                                panel.child(
                                    Input::new(&self.gold_price)
                                        .id("gold-scenario-price")
                                        .small()
                                        .prefix(t!("assets.gold.unit")),
                                )
                            })
                    })
            }
            Holding::Fiat(_) => v_flex(),
        };
        panel = panel.child(details);
        if let Some(symbol) = market_symbol
            && let Some(series) = book.series(&symbol)
            && series.bars.len() >= 2
        {
            let recent = series
                .bars
                .iter()
                .rev()
                .take(30)
                .rev()
                .map(|bar| (bar.date, bar.close))
                .collect();
            panel = panel.child(asset_mini_chart(recent, hidden, cx));
        }
        let identity = ledger::identity(row.holding);
        let account_positions = snapshot
            .positions()
            .iter()
            .filter(|position| ledger::identity(position.holding()) == identity);
        let mut distribution = BTreeMap::<_, Decimal>::new();
        for position in account_positions {
            *distribution.entry(position.account()).or_default() +=
                ledger::primary_amount(position.holding());
        }
        // 定期一笔一项，同名的别的存单不是它的分布或历史，这两块不显示。
        let single = matches!(row.holding, Holding::TermDeposit(_));
        if !single && distribution.len() > 1 {
            panel = panel.child(ui::caption(t!("assets.by_account"), cx)).child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .children(distribution.into_iter().map(|(account, amount)| {
                        h_flex()
                            .gap_2()
                            .child(ui::caption(account.to_owned(), cx))
                            .child(ui::number(masked(
                                || format::group_digits(&amount.normalize().to_string()),
                                hidden,
                            )))
                    })),
            );
        }
        let records = self
            .ledger
            .read(cx)
            .ledger()
            .snapshots()
            .iter()
            .rev()
            .filter_map(|record| {
                let amount = record
                    .holdings_of(row.account)
                    .filter(|holding| ledger::identity(holding) == identity)
                    .map(ledger::primary_amount)
                    .reduce(|a, b| a + b)?;
                Some((record.date(), amount))
            })
            .take(6)
            .collect::<Vec<_>>();
        if !single && !records.is_empty() {
            panel = panel.child(ui::caption(t!("assets.history"), cx)).child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .children(records.into_iter().map(|(date, amount)| {
                        h_flex()
                            .gap_2()
                            .child(ui::caption(date.format("%m-%d").to_string(), cx))
                            .child(ui::number(masked(
                                || format::group_digits(&amount.normalize().to_string()),
                                hidden,
                            )))
                    })),
            );
        }
        if let Some(code) = quote_code(row.holding).map(str::to_owned) {
            panel = panel.child(
                Button::new("asset-open-quote")
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .label(t!("assets.view_quote"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_quote(code.clone(), window, cx)
                    })),
            );
        }
        panel.into_any_element()
    }
}

fn asset_mini_chart(
    points: Vec<(chrono::NaiveDate, Decimal)>,
    hidden: bool,
    cx: &gpui_kit::App,
) -> Div {
    div().h_24().child(
        AreaChart::new(points)
            .id("asset-price-trend")
            .x(|(date, _)| SharedString::from(date.format("%m-%d").to_string()))
            .y(|(_, value)| value.to_f64().unwrap_or_default())
            .x_axis(false)
            .stroke(cx.theme().chart_1)
            .linear()
            .interactive(!hidden),
    )
}
