//! 行情页：左边是持仓和手动关注，右边是价格、涨跌、K 线和关键数据。
//! 股票的行情来自 Yahoo 日线；国内基金没有行情源，只显示你每期记录里记下的净值。

use rust_i18n::t;
use std::collections::BTreeMap;

use gpui_kit::component::{
    ActiveTheme as _, IconName, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    chart::{AreaChart, CandlestickChart},
    h_flex,
    input::Input,
    notification::Notification,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use ledger::{Fiat, Holding};
use market::Span;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};

use crate::format;
use crate::market_service::{IntradayStatus, MarketService, MarketStatus, SymbolSearch};
use crate::navigation::Destination;
use crate::preferences::FollowedQuote;
use crate::shell::Shell;
use crate::trends::ChartKind;
use crate::ui;

#[derive(Default)]
pub(crate) struct QuotesState {
    pub symbol: Option<String>,
    pub span: Span,
    pub chart: ChartKind,
    intraday: bool,
    filter: Option<ui::AssetClass>,
    pub point: Option<usize>,
}

/// 左边列表里的一项。
#[derive(Clone, Debug)]
struct Entry {
    code: String,
    title: String,
    subtitle: String,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Stock,
    Fund,
    Crypto(ledger::Crypto),
    Gold,
    Followed,
}

impl Entry {
    fn matches_symbol(&self, symbol: &str) -> bool {
        self.code == symbol || self.crypto_symbol().as_deref() == Some(symbol)
    }

    fn class(&self) -> ui::AssetClass {
        match self.kind {
            Kind::Stock | Kind::Followed => ui::AssetClass::Stock,
            Kind::Crypto(_) => ui::AssetClass::Crypto,
            Kind::Gold => ui::AssetClass::Gold,
            Kind::Fund => ui::AssetClass::Fund,
        }
    }

    fn crypto_symbol(&self) -> Option<String> {
        match self.kind {
            Kind::Crypto(asset) => market::Instrument::CryptoInUsd(asset).yahoo_symbol(),
            _ => None,
        }
    }

    fn is_fund(&self) -> bool {
        self.kind == Kind::Fund
    }

    /// 取行情要用到的 Yahoo 代码。基金没有。
    fn symbols(&self, display: Fiat) -> Vec<String> {
        match self.kind {
            Kind::Stock | Kind::Followed => vec![self.code.clone()],
            Kind::Crypto(asset) => market::Instrument::CryptoInUsd(asset)
                .yahoo_symbol()
                .into_iter()
                .collect(),
            Kind::Gold => [
                market::Instrument::GoldInUsd,
                market::Instrument::FiatInCny(Fiat::Usd),
                market::Instrument::FiatInCny(display),
            ]
            .iter()
            .filter_map(market::Instrument::yahoo_symbol)
            .collect(),
            Kind::Fund => Vec::new(),
        }
    }
}

fn market_label(code: &str) -> String {
    ledger::Symbol::parse(code)
        .map(|symbol| symbol.market().label().into_owned())
        .unwrap_or_default()
}

/// 行情区间的名字，例如「1月」。
fn span_label(span: Span) -> SharedString {
    match span {
        Span::Week => t!("span.week"),
        Span::Month => t!("span.month"),
        Span::Quarter => t!("span.quarter"),
        Span::HalfYear => t!("span.half_year"),
        Span::Year => t!("span.year"),
        Span::FiveYears => t!("span.five_years"),
    }
    .into()
}

impl Shell {
    /// 最新一期持仓里的股票和基金，各自去重。
    fn held_quote_entries(&self, cx: &Context<Self>) -> Vec<Entry> {
        let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
        if let Some(latest) = self.ledger.read(cx).ledger().latest() {
            for position in latest.positions() {
                match position.holding() {
                    Holding::Stock(stock) => {
                        let code = stock.symbol().code().to_owned();
                        entries.entry(code.clone()).or_insert(Entry {
                            title: code.clone(),
                            subtitle: market_label(&code),
                            code,
                            kind: Kind::Stock,
                        });
                    }
                    Holding::Fund(fund) => {
                        entries.entry(fund.code().to_owned()).or_insert(Entry {
                            code: fund.code().to_owned(),
                            title: fund.name().to_owned(),
                            subtitle: t!("quotes.fund_subtitle", code = fund.code()).into_owned(),
                            kind: Kind::Fund,
                        });
                    }
                    Holding::Crypto(balance) if balance.asset() != ledger::Crypto::Usdg => {
                        let code = balance.asset().code().to_owned();
                        entries.entry(format!("crypto:{code}")).or_insert(Entry {
                            title: code.clone(),
                            subtitle: t!("quotes.crypto_subtitle").into_owned(),
                            code,
                            kind: Kind::Crypto(balance.asset()),
                        });
                    }
                    Holding::Gold(_) | Holding::GoldBar(_) => {
                        entries.entry("gold".to_owned()).or_insert(Entry {
                            code: "GOLD".to_owned(),
                            title: t!("asset_class.gold").into_owned(),
                            subtitle: t!("quotes.gold_subtitle").into_owned(),
                            kind: Kind::Gold,
                        });
                    }
                    _ => {}
                }
            }
        }
        let rank = |entry: &Entry| match entry.kind {
            Kind::Stock => 0,
            Kind::Crypto(_) => 1,
            Kind::Gold => 2,
            Kind::Fund => 3,
            Kind::Followed => 4,
        };
        let mut list: Vec<Entry> = entries.into_values().collect();
        list.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.code.cmp(&b.code)));
        list
    }

    /// 持仓在前，手动关注的在后；已经持有的关注项只列在持仓里。
    fn quote_entries(&self, cx: &Context<Self>) -> Vec<Entry> {
        let mut entries = self.held_quote_entries(cx);
        let followed = self
            .preferences
            .read(cx)
            .followed_quotes()
            .iter()
            .filter(|quote| {
                !entries
                    .iter()
                    .any(|entry| entry.matches_symbol(&quote.symbol))
            })
            .map(|quote| Entry {
                code: quote.symbol.clone(),
                title: quote.name.clone(),
                subtitle: if quote.name == quote.symbol {
                    "Yahoo Finance".to_owned()
                } else {
                    quote.symbol.clone()
                },
                kind: Kind::Followed,
            })
            .collect::<Vec<_>>();
        entries.extend(followed);
        entries
    }

    /// 回车：关注第一条搜索结果；已经在列表里的直接选中。
    pub(crate) fn follow_first_search_result(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.quote_search.read(cx).value().to_string();
        let first = match self.market.read(cx).symbol_search(&query) {
            Some(SymbolSearch::Ready(results)) => results.first().cloned(),
            _ => None,
        };
        if let Some(result) = first {
            self.follow_search_result(result, window, cx);
        }
    }

    /// 关注一条搜索结果并选中它。已经在列表里的（持仓或已关注）只选中。
    fn follow_search_result(
        &mut self,
        result: market::SearchResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self
            .quote_entries(cx)
            .into_iter()
            .find(|entry| entry.matches_symbol(&result.symbol))
        {
            self.show_quote(entry.code, window, cx);
            return;
        }
        let quote = FollowedQuote {
            symbol: result.symbol,
            name: result.name,
        };
        let symbol = quote.symbol.clone();
        let saved = self
            .preferences
            .update(cx, |preferences, cx| preferences.follow_quote(quote, cx));
        if self.followed_saved(saved, window, cx) {
            self.show_quote(symbol, window, cx);
        }
    }

    fn unfollow_quote(&mut self, symbol: &str, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self
            .preferences
            .update(cx, |preferences, cx| preferences.unfollow_quote(symbol, cx));
        if self.followed_saved(saved, window, cx) {
            if self.quotes.symbol.as_deref() == Some(symbol) {
                self.quotes.symbol = None;
                self.quotes.point = None;
            }
            self.load_quote_history(cx);
            cx.notify();
        }
    }

    /// 关注列表保存后刷新行情；保存失败就提示。
    fn followed_saved(
        &mut self,
        saved: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match saved {
            Ok(()) => {
                self.refresh_market(false, cx);
                true
            }
            Err(error) => {
                window.push_notification(
                    Notification::error(t!("quotes.save_watchlist_failed", error = error)),
                    cx,
                );
                false
            }
        }
    }

    /// 取当前所选股票更长的历史，行情页打开和换股票时调用。
    pub(crate) fn load_quote_history(&mut self, cx: &mut Context<Self>) {
        let entries = self.quote_entries(cx);
        let selected = self
            .quotes
            .symbol
            .clone()
            .filter(|code| entries.iter().any(|entry| entry.code == *code))
            .or_else(|| entries.first().map(|entry| entry.code.clone()));
        let Some(code) = selected else { return };
        self.select_quote(code.clone(), cx);
        let display = self.preferences.read(cx).currency().fiat();
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.code == code && entry.kind != Kind::Followed)
        {
            let symbols = entry.symbols(display);
            if !symbols.is_empty() {
                MarketService::global(cx)
                    .update(cx, |market, cx| market.load_history(&symbols, cx));
            }
        }
        self.refresh_quote_intraday(false, cx);
    }

    pub(crate) fn refresh_quote_intraday(&self, force: bool, cx: &mut Context<Self>) {
        if self.destination == Destination::Quotes
            && self.quotes.intraday
            && let Some(symbol) = self
                .quote_entries(cx)
                .iter()
                .find(|entry| Some(entry.code.as_str()) == self.quotes.symbol.as_deref())
                .and_then(Entry::crypto_symbol)
        {
            self.market
                .update(cx, |market, cx| market.load_intraday(symbol, force, cx));
        }
    }

    fn select_quote(&mut self, code: String, cx: &mut Context<Self>) {
        if self.quotes.symbol.as_deref() != Some(code.as_str()) {
            self.quotes.intraday = self
                .quote_entries(cx)
                .iter()
                .find(|entry| entry.code == code)
                .is_some_and(|entry| entry.crypto_symbol().is_some());
            self.quotes.symbol = Some(code);
            self.quotes.point = None;
        }
    }

    /// 打开行情页并选中这只股票或基金。
    pub fn show_quote(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        self.select_quote(code, cx);
        self.quotes.filter = None;
        self.quote_search
            .update(cx, |input, cx| input.clean(window, cx));
        if self.destination == Destination::Quotes {
            self.load_quote_history(cx);
            cx.notify();
        } else {
            self.navigate(Destination::Quotes, window, cx);
        }
    }

    /// 直接选中某只（测试用）。
    #[doc(hidden)]
    pub fn quotes_select_for_test(&mut self, code: &str, cx: &mut Context<Self>) {
        self.select_quote(code.to_owned(), cx);
        self.load_quote_history(cx);
        cx.notify();
    }

    pub fn selected_quote(&self) -> Option<&str> {
        self.quotes.symbol.as_deref()
    }

    pub(crate) fn quotes_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.quote_entries(cx);
        let selected = self
            .quotes
            .symbol
            .as_ref()
            .and_then(|code| entries.iter().find(|entry| entry.code == *code))
            .or_else(|| entries.first());

        let list = self.quote_list(&entries, selected, cx);
        let detail = match selected {
            Some(entry) if entry.crypto_symbol().is_some() && self.quotes.intraday => {
                self.intraday_detail(entry, cx)
            }
            Some(entry) if entry.is_fund() => self.fund_detail(entry, cx),
            Some(entry) => self.stock_detail(entry, window, cx),
            None => ui::caption(t!("quotes.empty_hint"), cx).into_any_element(),
        };
        h_flex()
            .id("quotes")
            .test_support()
            .size_full()
            .child(
                div()
                    .id("quote-list")
                    .w(px(312.))
                    .bg(cx.theme().secondary)
                    .flex_shrink_0()
                    .h_full()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .overflow_y_scroll()
                    .child(list),
            )
            .child(
                div()
                    .id("quote-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .text_color(cx.theme().foreground)
                    .child(detail),
            )
            .into_any_element()
    }

    fn quote_list(
        &self,
        entries: &[Entry],
        selected: Option<&Entry>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = self.quote_search.read(cx).value().trim().to_lowercase();
        let filter = self.quotes.filter;
        let filters = [
            ("quote-filter-held", t!("quotes.filter.held"), None),
            (
                "quote-filter-stock",
                t!("asset_class.stock"),
                Some(ui::AssetClass::Stock),
            ),
            (
                "quote-filter-crypto",
                t!("asset_class.crypto"),
                Some(ui::AssetClass::Crypto),
            ),
            (
                "quote-filter-gold",
                t!("asset_class.gold"),
                Some(ui::AssetClass::Gold),
            ),
            (
                "quote-filter-fund",
                t!("asset_class.fund"),
                Some(ui::AssetClass::Fund),
            ),
        ];
        let matches_query = |entry: &&Entry| {
            [&entry.code, &entry.title, &entry.subtitle]
                .into_iter()
                .any(|text| text.to_lowercase().contains(&query))
        };
        let held = entries
            .iter()
            .filter(|entry| entry.kind != Kind::Followed)
            .filter(|entry| filter.is_none_or(|class| entry.class() == class))
            .filter(matches_query);
        let column = v_flex()
            .gap_2()
            .p_2()
            .child(
                Input::new(&self.quote_search)
                    .id("quote-search")
                    .small()
                    .prefix(IconName::Search),
            )
            .child(
                ui::range_chips(
                    "quote-filters",
                    filters.clone().map(|(id, label, value)| {
                        ui::Toggle::new(id).label(label).checked(filter == value)
                    }),
                )
                .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.quotes.filter = filters[index].2;
                        cx.notify();
                    }
                })),
            )
            .child(
                h_flex()
                    .px_3()
                    .gap_3()
                    .child(ui::caption(t!("assets.column.name"), cx).flex_1())
                    .child(
                        ui::caption(t!("quotes.column.price"), cx)
                            .w(px(80.))
                            .text_right(),
                    )
                    .child(
                        ui::caption(t!("quotes.column.change"), cx)
                            .w(px(72.))
                            .text_center(),
                    ),
            )
            .when(
                held.clone().next().is_none() && query.is_empty(),
                |column| column.child(ui::caption(t!("quotes.no_match"), cx).px_3()),
            )
            .children(held.map(|entry| self.quote_row(entry, selected, cx)));
        let followed = entries
            .iter()
            .filter(|entry| entry.kind == Kind::Followed)
            .filter(matches_query)
            .peekable();
        column
            .when(followed.clone().next().is_some(), |column| {
                column.child(
                    v_flex()
                        .id("quote-followed")
                        .test_support()
                        .gap_2()
                        .pt_3()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(ui::caption(t!("quotes.followed"), cx).px_3())
                        .children(followed.map(|entry| self.quote_row(entry, selected, cx))),
                )
            })
            .when(!query.is_empty(), |column| {
                column.child(self.search_results(entries, cx))
            })
            .into_any_element()
    }

    /// 在 Yahoo Finance 上搜到、还不在列表里的行情，点一下就关注。
    fn search_results(&self, entries: &[Entry], cx: &mut Context<Self>) -> AnyElement {
        let query = self.quote_search.read(cx).value().to_string();
        let market = self.market.read(cx);
        let message = |text: std::borrow::Cow<'static, str>| {
            Some(ui::caption(text, cx).px_3().into_any_element())
        };
        let (rows, note): (Vec<AnyElement>, Option<AnyElement>) = match market.symbol_search(&query)
        {
            None | Some(SymbolSearch::Loading) => {
                (Vec::new(), message(t!("quotes.search.loading")))
            }
            Some(SymbolSearch::Failed) => (Vec::new(), message(t!("quotes.search.failed"))),
            Some(SymbolSearch::Ready(results)) => {
                let rows: Vec<AnyElement> = results
                    .iter()
                    .filter(|result| {
                        !entries
                            .iter()
                            .any(|entry| entry.matches_symbol(&result.symbol))
                    })
                    .map(|result| self.search_result_row(result, cx))
                    .collect();
                let note = match (results.is_empty(), rows.is_empty()) {
                    (true, _) => message(t!("quotes.search.none")),
                    (false, true) => message(t!("quotes.search.all_listed")),
                    _ => None,
                };
                (rows, note)
            }
        };
        v_flex()
            .id("quote-search-results")
            .test_support()
            .gap_1()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(ui::caption("Yahoo Finance", cx).px_3())
            .children(note)
            .children(rows)
            .into_any_element()
    }

    fn search_result_row(&self, result: &market::SearchResult, cx: &Context<Self>) -> AnyElement {
        let detail = [result.kind.as_str(), result.exchange.as_str()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let picked = result.clone();
        Button::new(SharedString::from(format!(
            "quote-result-{}",
            result.symbol
        )))
        .ghost()
        .w_full()
        .h(px(52.))
        .px_3()
        .accessibility_label(t!("quotes.follow_symbol", symbol = result.symbol))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(ui::asset_avatar(
                    ui::AssetClass::Stock,
                    &result.symbol,
                    &result.name,
                    cx,
                ))
                .child(
                    ui::asset_title(
                        result.name.clone(),
                        ui::caption(
                            if detail.is_empty() {
                                result.symbol.clone()
                            } else {
                                format!("{} · {detail}", result.symbol)
                            },
                            cx,
                        )
                        .truncate(),
                    )
                    .flex_1(),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1()
                        .text_color(cx.theme().primary)
                        .child(gpui_kit::component::Icon::new(IconName::Plus).xsmall())
                        .child(ui::caption(t!("quotes.follow"), cx).text_color(cx.theme().primary)),
                ),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.follow_search_result(picked.clone(), window, cx)
        }))
        .into_any_element()
    }

    fn quote_row(&self, entry: &Entry, selected: Option<&Entry>, cx: &Context<Self>) -> AnyElement {
        let prefs = self.preferences.read(cx);
        let display = prefs.currency().fiat();
        let hidden = prefs.amounts_hidden();
        let book = self.market.read(cx).book();
        let code = entry.code.clone();
        let picked = code.clone();
        let (price, pill, closes) = if entry.is_fund() {
            (
                ui::two_line(
                    ui::number(if hidden {
                        format::HIDDEN.to_owned()
                    } else {
                        self.latest_fund_nav(&entry.code, cx)
                            .map_or("—".to_owned(), |nav| nav.normalize().to_string())
                    }),
                    t!("quotes.nav"),
                    cx,
                ),
                div().w(px(72.)),
                Vec::new(),
            )
        } else {
            let feed = self.feed(entry, book, display);
            let feed_book = feed.book(book);
            let closes = valuation::sparkline(feed_book, &feed.symbol, 30);
            let latest = feed_book.latest(&feed.symbol).map(|price| price.value);
            let price = if entry.kind == Kind::Followed {
                ui::number(latest.map_or("—".to_owned(), |value| {
                    QuoteCurrency::Yahoo("").format(value)
                }))
            } else {
                ui::price(latest, None, false)
            };
            (
                price,
                ui::change_pill(feed_book.change_percent(&feed.symbol), cx),
                closes,
            )
        };
        let id = SharedString::from(format!("quote-{code}"));
        let selected = selected.is_some_and(|selected| entry.code == selected.code);
        let content = h_flex()
            .w_full()
            .gap_2()
            .child(ui::asset_avatar(
                entry.class(),
                &entry.code,
                &entry.title,
                cx,
            ))
            .child(
                ui::asset_title(
                    entry.title.clone(),
                    if closes.len() < 2 {
                        ui::caption(entry.subtitle.clone(), cx).truncate()
                    } else {
                        ui::sparkline(format!("quote-sparkline-{code}"), &closes, cx)
                    },
                )
                .flex_1(),
            )
            .child(price.flex_shrink_0())
            .child(pill.flex_shrink_0());
        let pick = cx.listener(move |this, _, _, cx| {
            this.select_quote(picked.clone(), cx);
            this.load_quote_history(cx);
            cx.notify();
        });
        if entry.kind == Kind::Followed {
            Button::new(id)
                .ghost()
                .w_full()
                .h(px(52.))
                .px_3()
                .selected(selected)
                .accessibility_label(entry.title.clone())
                .child(content)
                .on_click(pick)
                .into_any_element()
        } else {
            h_flex()
                .id(id)
                .test_support()
                .px_3()
                .h(px(52.))
                .rounded_md()
                .cursor_pointer()
                .when(selected, |row| row.bg(cx.theme().list_active))
                .child(content)
                .on_click(pick)
                .into_any_element()
        }
    }

    fn latest_fund_nav(&self, code: &str, cx: &Context<Self>) -> Option<Decimal> {
        self.ledger
            .read(cx)
            .ledger()
            .latest()?
            .positions()
            .iter()
            .find_map(|position| match position.holding() {
                Holding::Fund(fund) if fund.code() == code => Some(fund.nav()),
                _ => None,
            })
    }

    fn span_controls(&self, crypto: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let span = self.quotes.span;
        let kind = self.quotes.chart;
        let intraday = crypto && self.quotes.intraday;
        let options = crypto
            .then(|| {
                ui::Toggle::new("span-1d")
                    .label(t!("span.day"))
                    .checked(intraday)
            })
            .into_iter()
            .chain(Span::ALL.map(|option| {
                ui::Toggle::new(SharedString::from(format!("span-{}", option.code())))
                    .label(span_label(option))
                    .checked(!intraday && option == span)
            }));
        h_flex()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(ui::range_chips("quote-span", options).on_click(cx.listener(
                move |this, checked: &Vec<bool>, _, cx| {
                    if let Some(index) = checked.iter().position(|on| *on) {
                        this.quotes.intraday = crypto && index == 0;
                        this.quotes.point = None;
                        if this.quotes.intraday {
                            this.refresh_quote_intraday(false, cx);
                        } else {
                            this.quotes.span = Span::ALL[index - usize::from(crypto)];
                            this.load_quote_history(cx);
                        }
                        cx.notify();
                    }
                },
            )))
            .when(!intraday, |row| {
                row.child(
                    ui::range_chips(
                        "quote-chart",
                        [
                            ui::Toggle::new("quote-area")
                                .label(t!("quotes.chart.line"))
                                .checked(kind == ChartKind::Area),
                            ui::Toggle::new("quote-candles")
                                .label(t!("quotes.chart.candles"))
                                .checked(kind == ChartKind::Candles),
                        ],
                    )
                    .on_click(cx.listener(
                        |this, checked: &Vec<bool>, _, cx| {
                            if let Some(index) = checked.iter().position(|on| *on) {
                                this.quotes.chart = if index == 0 {
                                    ChartKind::Area
                                } else {
                                    ChartKind::Candles
                                };
                                this.quotes.point = None;
                                cx.notify();
                            }
                        },
                    )),
                )
            })
    }

    fn quote_scrub<E: IntoElement>(
        &self,
        chart: E,
        count: usize,
        gutter: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<E> {
        let shell = cx.weak_entity();
        ui::scrub_chart("quote-scrub", chart, count, gutter, move |point, _, cx| {
            shell
                .update(cx, |this, cx| {
                    if this.quotes.point != point {
                        this.quotes.point = point;
                        cx.notify();
                    }
                })
                .ok();
        })
    }

    fn stock_detail(&self, entry: &Entry, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let events_card = self.corporate_events_card(entry, cx);
        let service = self.market.read(cx);
        let real = service.book();
        let display = self.preferences.read(cx).currency().fiat();
        let feed = self.feed(entry, real, display);
        let book = feed.book(real);
        let span = self.quotes.span;
        let crypto = entry.crypto_symbol().is_some();
        let followed = entry.kind == Kind::Followed;
        let loading = if followed {
            service.is_refreshing()
        } else {
            service.is_loading_history()
        };
        let bars = market::bars_in(book, &feed.symbol, span);
        let stats = market::stats(book, &feed.symbol, span);
        let point = self.quotes.point.and_then(|index| bars.get(index));
        let price = point
            .map(|bar| bar.close)
            .or_else(|| stats.as_ref().map(|stats| stats.price));
        let (rise, fall) = format::rise_fall(cx);
        let muted = cx.theme().muted_foreground;
        let price_text = |price: Decimal| feed.currency.format(price);
        let height = 276.;
        let chart: AnyElement = if bars.len() < 2 {
            v_flex()
                .h(px(height))
                .justify_center()
                .items_center()
                .child(ui::caption(
                    if loading {
                        t!("quotes.chart.loading")
                    } else {
                        t!("quotes.chart.not_enough")
                    },
                    cx,
                ))
                .into_any_element()
        } else {
            let is_candle = self.quotes.chart == ChartKind::Candles;
            let low = bars
                .iter()
                .map(|bar| if is_candle { bar.low } else { bar.close })
                .min()
                .unwrap_or_default();
            let high = bars
                .iter()
                .map(|bar| if is_candle { bar.high } else { bar.close })
                .max()
                .unwrap_or_default();
            let min = low.to_f64().unwrap_or_default();
            let max = high.to_f64().unwrap_or_default();
            // K 线的纵向范围固定是最低到最高价，刻度取范围内的整齐数值；
            // 折线把范围放宽到整齐的上下限，网格线和刻度对齐。
            let scale = format::NiceScale::new(min, max, 5);
            let (min, max, ticks, step) = if is_candle {
                let (ticks, step) = format::NiceScale::ticks_within(min, max, 5);
                (min, max, ticks, step)
            } else {
                (scale.low, scale.high, scale.ticks(), scale.step)
            };
            let key = format!("{}-{}", entry.code, span.code());
            let count = bars.len();
            let date = |bar: &market::Bar| SharedString::from(bar.date.format("%m-%d").to_string());
            let graph = if is_candle {
                div()
                    .id("quote-candle-chart")
                    .test_support()
                    .h(px(height))
                    .w_full()
                    .child(
                        CandlestickChart::new(bars.clone())
                            .id("quote-candles-plot")
                            .x(date)
                            .open(|bar| bar.open.to_f64().unwrap_or_default())
                            .high(|bar| bar.high.to_f64().unwrap_or_default())
                            .low(|bar| bar.low.to_f64().unwrap_or_default())
                            .close(|bar| bar.close.to_f64().unwrap_or_default())
                            .bullish(rise)
                            .bearish(fall)
                            .grid(false)
                            .interactive(false)
                            .tick_margin((count / 6).max(1))
                            .appear_key(key)
                            .accessibility_label(t!(
                                "quotes.chart.candles_label",
                                code = entry.code
                            )),
                    )
                    .into_any_element()
            } else {
                let color = stats
                    .as_ref()
                    .and_then(|s| s.span_change_percent)
                    .map_or(muted, |p| ui::change_color(p, cx));
                div()
                    .id("quote-area-chart")
                    .test_support()
                    .h(px(height))
                    .w_full()
                    .child(
                        AreaChart::new(bars.clone())
                            .id("quote-area-plot")
                            .x(date)
                            .y(|bar| bar.close.to_f64().unwrap_or_default())
                            .stroke(color)
                            .fill(color.opacity(0.15))
                            .linear()
                            .point_count(count)
                            .y_domain(min, max)
                            .y_tick_count(scale.count())
                            .y_axis(false)
                            .tick_margin((count / 6).max(1))
                            .appear_key(key)
                            .interactive(false)
                            .accessibility_label(t!("quotes.chart.daily_label", code = entry.code)),
                    )
                    .into_any_element()
            };
            h_flex()
                .items_start()
                .child(div().flex_1().min_w_0().child(self.quote_scrub(
                    graph,
                    count,
                    gpui_kit::px(0.),
                    cx,
                )))
                .child(value_axis(min, max, height, &ticks, step, axis_label).text_color(muted))
                .into_any_element()
        };
        let caption = point.map(|bar| bar.date.to_string()).or_else(|| {
            if crypto {
                Some(t!("quotes.since_midnight").into_owned())
            } else {
                stats.as_ref().map(|stats| {
                    t!("quotes.close_on", date = stats.price_date.format("%m-%d")).into_owned()
                })
            }
        });
        let delta = stats
            .as_ref()
            .and_then(|s| s.change.map(|amount| (amount, s.change_percent)));
        let daily = stats.as_ref().and_then(|s| s.span_change_percent);
        let failed = if followed {
            matches!(service.status(), MarketStatus::Updated { failed, .. } if failed.contains(&feed.symbol))
        } else {
            entry
                .symbols(display)
                .iter()
                .any(|symbol| service.history_failed().contains(symbol))
        };
        let symbol = entry.code.clone();
        let columns = if window.viewport_size().width >= px(1120.) {
            4
        } else {
            2
        };
        v_flex()
            .id("quote-stock")
            .test_support()
            .gap_4()
            .child(self.quote_heading(entry, feed.currency, price, delta, caption, cx))
            .child(chart)
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .justify_between()
                    .child(self.span_controls(crypto, cx))
                    .when_some(daily, |row, p| row.child(ui::change_percent(p, cx)))
                    .when(followed, |row| {
                        row.child(
                            Button::new("quote-unfollow")
                                .small()
                                .outline()
                                .label(t!("quotes.unfollow"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.unfollow_quote(&symbol, window, cx)
                                })),
                        )
                    }),
            )
            .when(failed && followed, |column| {
                column.child(
                    h_flex()
                        .gap_2()
                        .child(ui::caption(t!("quotes.unavailable"), cx))
                        .child(
                            Button::new("quote-follow-retry")
                                .small()
                                .outline()
                                .label(t!("common.retry"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.refresh_market(true, cx)),
                                ),
                        ),
                )
            })
            .when(failed && !followed, |column| {
                column.child(ui::info_tip(
                    "quote-history-info",
                    t!("quotes.history_cached"),
                ))
            })
            .children(self.market_holding_card(entry, cx))
            .children(events_card)
            .when_some(stats, |column, stats| {
                let stat = |label, value| ui::stat(label, price_text(value), cx);
                let cells = [
                    if crypto {
                        ui::stat(
                            t!("quotes.local_midnight"),
                            book.change_reference(&feed.symbol)
                                .map_or("—".to_owned(), price_text),
                            cx,
                        )
                    } else {
                        stat(t!("quotes.stat.open"), stats.open)
                    },
                    stat(t!("quotes.stat.high"), stats.high),
                    stat(t!("quotes.stat.low"), stats.low),
                    ui::stat(
                        t!("quotes.stat.previous_close"),
                        stats.previous_close.map_or("—".to_owned(), price_text),
                        cx,
                    ),
                    stat(t!("quotes.stat.span_high"), stats.span_high),
                    stat(t!("quotes.stat.span_low"), stats.span_low),
                    stat(t!("quotes.stat.year_high"), stats.year_high),
                    stat(t!("quotes.stat.year_low"), stats.year_low),
                ];
                column.child(
                    v_flex()
                        .gap_2()
                        .id("quote-stats")
                        .test_support()
                        .child(ui::section_header(
                            t!("quotes.stats"),
                            None,
                            None::<gpui_kit::Div>,
                            cx,
                        ))
                        .child(ui::stat_grid(columns, cells)),
                )
            })
            .into_any_element()
    }

    fn quote_heading(
        &self,
        entry: &Entry,
        currency: QuoteCurrency<'_>,
        price: Option<Decimal>,
        change: Option<(Decimal, Option<Decimal>)>,
        caption: Option<String>,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let text = price.map_or("—".to_owned(), |price| currency.format(price));
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::asset_avatar(
                        entry.class(),
                        &entry.code,
                        &entry.title,
                        cx,
                    ))
                    .child(ui::asset_title(
                        entry.title.clone(),
                        ui::caption(entry.subtitle.clone(), cx),
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .id("quote-price")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(text.clone())
                    .child(ui::fade_price(
                        ui::display(text),
                        self.market.read(cx).price_fade(),
                    ))
                    .when(entry.kind == Kind::Gold, |row| {
                        row.child(ui::caption(t!("quotes.per_gram"), cx))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().id("quote-change").test_support().children(
                        change.map(|(amount, percent)| currency.change(amount, percent, cx)),
                    ))
                    .children(caption.map(|date| ui::caption(date, cx))),
            )
    }

    fn intraday_detail(&self, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let service = self.market.read(cx);
        let symbol = entry.crypto_symbol().expect("crypto entry has a symbol");
        let book = service.book();
        let ready = match service.intraday(&symbol) {
            Some(IntradayStatus::Ready(bars)) => Some(bars.as_slice()),
            _ => None,
        };
        let point = self
            .quotes
            .point
            .and_then(|index| ready.and_then(|bars| bars.get(index)));
        let start = market::day_start(chrono::Local::now());
        let first = ready.and_then(|bars| bars.first());
        let last = ready.and_then(|bars| bars.last());
        let reference = book.change_reference(&symbol).or_else(|| {
            first
                .zip(start)
                .filter(|(bar, start)| bar.time - *start < chrono::Duration::minutes(15))
                .map(|(bar, _)| bar.open)
        });
        let live = book
            .series(&symbol)
            .and_then(|series| series.quote)
            .filter(|quote| last.is_none_or(|bar| quote.as_of >= bar.time))
            .map(|quote| quote.price)
            .or_else(|| last.map(|bar| bar.close))
            .or_else(|| book.latest(&symbol).map(|price| price.value));
        let price = point.map(|bar| bar.close).or(live);
        let change = reference
            .zip(price)
            .map(|(before, after)| valuation::change(before, after));
        let caption = point
            .map(|bar| {
                bar.time
                    .with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string()
            })
            .or_else(|| Some(t!("quotes.since_midnight").into_owned()));
        let mut stats = None;
        let height = 276.;
        let chart: AnyElement = match service.intraday(&symbol) {
            Some(IntradayStatus::Ready(bars)) => {
                let lo = bars.iter().map(|bar| bar.low).min().unwrap_or_default();
                let hi = bars.iter().map(|bar| bar.high).max().unwrap_or_default();
                let min = lo.min(reference.unwrap_or(lo)).to_f64().unwrap_or_default();
                let max = hi.max(reference.unwrap_or(hi)).to_f64().unwrap_or_default();
                let scale = format::NiceScale::new(min, max, 5);
                let (min, max) = (scale.low, scale.high);
                let color = reference
                    .zip(live)
                    .map_or(cx.theme().muted_foreground, |(before, price)| {
                        ui::change_color(price - before, cx)
                    });
                let count = bars.len();
                let graph = div().w_full().h(px(height)).child(
                    AreaChart::new(bars.clone())
                        .id("quote-intraday-plot")
                        .x(|bar| {
                            SharedString::from(
                                bar.time
                                    .with_timezone(&chrono::Local)
                                    .format("%H:%M")
                                    .to_string(),
                            )
                        })
                        .y(|bar| bar.close.to_f64().unwrap_or_default())
                        .stroke(color)
                        .fill(color.opacity(0.))
                        .linear()
                        .grid(false)
                        .y_domain(min, max)
                        .point_count(count)
                        .y_axis(false)
                        .x_tick_count(5)
                        .interactive(false)
                        .appear_key(entry.code.clone())
                        .when_some(reference, |chart, value| {
                            chart.reference_line(value.to_f64().unwrap_or_default())
                        })
                        .accessibility_label(t!("quotes.chart.intraday_label", code = entry.code)),
                );
                stats = Some([
                    ui::stat(
                        t!("quotes.local_midnight"),
                        reference.map_or("—".to_owned(), |value| money_text(value, Fiat::Usd)),
                        cx,
                    ),
                    ui::stat(t!("quotes.stat.day_high"), money_text(hi, Fiat::Usd), cx),
                    ui::stat(t!("quotes.stat.day_low"), money_text(lo, Fiat::Usd), cx),
                ]);
                h_flex()
                    .id("quote-intraday-chart")
                    .test_support()
                    .child(div().flex_1().min_w_0().child(self.quote_scrub(
                        graph,
                        count,
                        px(0.),
                        cx,
                    )))
                    .child(
                        value_axis(min, max, height, &scale.ticks(), scale.step, axis_label)
                            .text_color(cx.theme().muted_foreground),
                    )
                    .into_any_element()
            }
            Some(IntradayStatus::Loading) => v_flex()
                .h(px(height))
                .justify_center()
                .items_center()
                .child(ui::caption(t!("quotes.intraday.loading"), cx))
                .into_any_element(),
            Some(IntradayStatus::Unavailable) | None => v_flex()
                .h(px(height))
                .justify_center()
                .items_center()
                .gap_2()
                .child(ui::caption(t!("quotes.intraday.unavailable"), cx))
                .child(
                    gpui_kit::component::button::Button::new("quote-intraday-retry")
                        .h_8()
                        .px_3()
                        .rounded_lg()
                        .label(t!("common.retry"))
                        .on_click(
                            cx.listener(|this, _, _, cx| this.refresh_quote_intraday(true, cx)),
                        ),
                )
                .into_any_element(),
        };
        v_flex()
            .id("quote-stock")
            .test_support()
            .gap_4()
            .child(self.quote_heading(
                entry,
                QuoteCurrency::Fiat(Fiat::Usd),
                price,
                change,
                caption,
                cx,
            ))
            .child(chart)
            .child(self.span_controls(true, cx))
            .children(self.market_holding_card(entry, cx))
            .when_some(stats, |column, cells| {
                column.child(
                    div()
                        .id("quote-stats")
                        .test_support()
                        .child(ui::stat_grid(3, cells)),
                )
            })
            .into_any_element()
    }

    /// 分红与拆股：近 12 个月每股分红、股息率、按持有数量估算的年股息，
    /// 最新一期记录之后发生的拆股提示，以及最近几次事件。
    fn corporate_events_card(&self, entry: &Entry, cx: &Context<Self>) -> Option<AnyElement> {
        if !matches!(entry.kind, Kind::Stock | Kind::Followed) {
            return None;
        }
        let service = self.market.read(cx);
        let book = service.book();
        let series = book.series(&entry.code)?;
        let prefs = self.preferences.read(cx);
        let hidden = prefs.amounts_hidden();
        let currency = self.feed(entry, book, prefs.currency().fiat()).currency;
        let today = chrono::Local::now().date_naive();
        let summary = market::dividend_summary(book, &entry.code, today);
        // 最新一期记录里持有的股数，以及那一期的日期。
        let held = (entry.kind == Kind::Stock)
            .then(|| self.ledger.read(cx).ledger().latest())
            .flatten()
            .and_then(|snapshot| {
                valuation::stock_rows(snapshot, book, Fiat::Usd)
                    .into_iter()
                    .find(|row| row.symbol == entry.code)
                    .map(|row| (row.quantity, snapshot.date()))
            });
        let splits = held.map_or_else(Vec::new, |(_, recorded)| {
            market::splits_after(book, &entry.code, recorded)
        });
        let ratio = |numerator: Decimal, denominator: Decimal| {
            format!("{}:{}", numerator.normalize(), denominator.normalize())
        };
        let mut cells = Vec::new();
        if let Some(summary) = summary {
            cells.push(ui::stat(
                t!("dividends.trailing"),
                if summary.count == 0 {
                    "—".to_owned()
                } else {
                    t!(
                        "dividends.trailing.value",
                        amount = currency.format(summary.trailing),
                        count = summary.count
                    )
                    .into_owned()
                },
                cx,
            ));
            cells.push(ui::stat(
                t!("dividends.yield"),
                summary
                    .yield_percent
                    .map_or("—".to_owned(), |percent| format::percent(percent, false)),
                cx,
            ));
            cells.push(ui::stat(
                t!("dividends.last"),
                format!(
                    "{} · {}",
                    summary.last.0.format("%Y-%m-%d"),
                    currency.format(summary.last.1)
                ),
                cx,
            ));
            if let Some((quantity, _)) = held.filter(|_| summary.count > 0) {
                cells.push(ui::stat(
                    t!("dividends.estimate"),
                    if hidden {
                        format::HIDDEN.to_owned()
                    } else {
                        currency.format(quantity * summary.trailing)
                    },
                    cx,
                ));
            }
        }
        let warnings = splits.iter().filter_map(|event| match *event {
            market::CorporateEvent::Split {
                date,
                numerator,
                denominator,
            } => {
                let recorded = held.map(|(_, recorded)| recorded)?;
                Some(
                    h_flex()
                        .id(SharedString::from(format!("quote-split-warning-{date}")))
                        .test_support()
                        .gap_2()
                        .items_start()
                        .p_3()
                        .rounded_md()
                        .bg(cx.theme().warning.opacity(0.12))
                        .child(
                            gpui_kit::component::Icon::new(IconName::TriangleAlert)
                                .size_4()
                                .text_color(cx.theme().warning),
                        )
                        .child(div().flex_1().text_sm().child(t!(
                            "dividends.split_warning",
                            date = date,
                            ratio = ratio(numerator, denominator),
                            recorded = recorded,
                            factor = (numerator / denominator).normalize()
                        ))),
                )
            }
            market::CorporateEvent::Dividend { .. } => None,
        });
        let recent: Vec<market::CorporateEvent> =
            series.events.iter().rev().take(8).copied().collect();
        let rows = recent.iter().map(|event| {
            let (kind, detail, key) = match *event {
                market::CorporateEvent::Dividend { amount, .. } => (
                    t!("dividends.dividend"),
                    t!("dividends.per_share", amount = currency.format(amount)).into_owned(),
                    "dividend",
                ),
                market::CorporateEvent::Split {
                    numerator,
                    denominator,
                    ..
                } => (
                    t!("dividends.split"),
                    ratio(numerator, denominator),
                    "split",
                ),
            };
            h_flex()
                .id(SharedString::from(format!(
                    "quote-event-{}-{key}",
                    event.date()
                )))
                .test_support()
                .gap_3()
                .py_1()
                .text_sm()
                .child(
                    div()
                        .w(px(96.))
                        .font_features(ui::tabular_numbers())
                        .child(event.date().format("%Y-%m-%d").to_string()),
                )
                .child(ui::caption(kind, cx).w(px(40.)))
                .child(ui::number(detail).flex_1().text_left())
        });
        let empty = recent.is_empty().then(|| {
            ui::caption(
                if service.is_loading_history() || service.is_refreshing() {
                    t!("dividends.loading")
                } else {
                    t!("dividends.none")
                },
                cx,
            )
        });
        let columns = if cells.len() > 2 { 2 } else { 1 };
        Some(
            v_flex()
                .id("quote-events")
                .test_support()
                .gap_2()
                .child(ui::section_header(
                    t!("dividends.title"),
                    None,
                    Some(ui::info_tip("quote-events-info", t!("dividends.info"))),
                    cx,
                ))
                .children(warnings)
                .when(!cells.is_empty(), |column| {
                    column.child(ui::stat_grid(columns, cells))
                })
                .children(empty)
                .children(rows)
                .into_any_element(),
        )
    }

    fn market_holding_card(&self, entry: &Entry, cx: &Context<Self>) -> Option<AnyElement> {
        let snapshot = self.ledger.read(cx).ledger().latest()?;
        let book = self.market.read(cx).book();
        let prefs = self.preferences.read(cx);
        let display = prefs.currency().fiat();
        let hidden = prefs.amounts_hidden();
        let (quantity, unit, value, average, pnl) = match entry.kind {
            Kind::Stock => {
                let trade = ledger::Symbol::parse(&entry.code).ok()?.trading_currency();
                let row = valuation::stock_rows(snapshot, book, display)
                    .into_iter()
                    .find(|row| row.symbol == entry.code)?;
                let average = valuation::stock_rows(snapshot, book, trade)
                    .into_iter()
                    .find(|row| row.symbol == entry.code)
                    .and_then(|row| row.average_cost())
                    .map(|cost| money_text(cost, trade));
                (
                    row.quantity,
                    t!("quotes.unit.shares"),
                    row.value,
                    average,
                    row.profit.map(|profit| (profit, row.profit_percent)),
                )
            }
            Kind::Crypto(asset) => {
                let row = valuation::crypto_rows(snapshot, book, display)
                    .into_iter()
                    .find(|row| row.asset == asset)?;
                let average = valuation::crypto_rows(snapshot, book, Fiat::Usd)
                    .into_iter()
                    .find(|row| row.asset == asset)
                    .and_then(|row| row.average_cost())
                    .map(|cost| money_text(cost, Fiat::Usd));
                (
                    row.amount,
                    std::borrow::Cow::Borrowed(asset.code()),
                    row.value,
                    average,
                    row.profit.map(|profit| (profit, row.profit_percent)),
                )
            }
            Kind::Gold => {
                let gold = valuation::gold_summary(snapshot, book, display);
                (
                    gold.total_grams,
                    t!("quotes.unit.grams"),
                    gold.value,
                    None,
                    None,
                )
            }
            Kind::Fund | Kind::Followed => return None,
        };
        let masked = |text: String| {
            if hidden {
                format::HIDDEN.to_owned()
            } else {
                text
            }
        };
        // 还有持仓缺最新价时总资产偏小，占比会虚高，先不显示。
        let live = valuation::value_snapshot(snapshot, book, display, valuation::Basis::Latest);
        let share = value
            .filter(|_| live.missing() == 0)
            .and_then(|value| valuation::percent_of(value, live.assets()));
        let daily = valuation::instrument_today_pnl(snapshot, book, display, &entry.code);
        Some(
            ui::card(cx)
                .id("quote-holding")
                .test_support()
                .gap_3()
                .child(ui::section_header(
                    t!("quotes.my_holding"),
                    None,
                    Some(self.quote_asset_button(entry.code.clone(), cx)),
                    cx,
                ))
                .child(ui::stat_grid(
                    2,
                    [
                        ui::stat(
                            t!("quotes.market_value"),
                            value.map_or("—".to_owned(), |value| {
                                ui::money(value, display, hidden)
                            }),
                            cx,
                        ),
                        ui::stat(
                            t!("form_quantity"),
                            masked(format!(
                                "{} {unit}",
                                format::group_digits(&quantity.normalize().to_string())
                            )),
                            cx,
                        ),
                        ui::stat(
                            t!("assets.average_price"),
                            average.map_or("—".to_owned(), masked),
                            cx,
                        ),
                        ui::stat(
                            t!("quotes.share_of_assets"),
                            share.map_or("—".to_owned(), |share| format::percent(share, false)),
                            cx,
                        ),
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(ui::caption(t!("assets.column.pnl"), cx))
                            .child(pnl.map_or_else(
                                || ui::number("—"),
                                |(amount, percent)| ui::pnl(amount, percent, display, hidden, cx),
                            )),
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(ui::caption(t!("overview.today"), cx))
                            .child(if daily.count > 0 {
                                ui::pnl(daily.amount, daily.percent, display, hidden, cx)
                            } else {
                                ui::number("—")
                            }),
                    ],
                ))
                .into_any_element(),
        )
    }

    fn quote_asset_button(
        &self,
        code: String,
        cx: &Context<Self>,
    ) -> gpui_kit::component::button::Button {
        gpui_kit::component::button::Button::new("quote-to-holdings")
            .h_8()
            .px_3()
            .rounded_lg()
            .outline()
            .label(t!("quotes.view_in_assets"))
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_asset_quote(&code, window, cx)),
            )
    }

    /// 这一项的行情从哪来：实际的行情簿，或者现算的黄金每克价格。
    fn feed<'a>(&self, entry: &Entry, book: &'a market::PriceBook, display: Fiat) -> Feed<'a> {
        match entry.kind {
            Kind::Stock => Feed {
                tmp: None,
                symbol: entry.code.clone(),
                currency: QuoteCurrency::Fiat(
                    ledger::Symbol::parse(&entry.code)
                        .map(|symbol| symbol.trading_currency())
                        .unwrap_or(Fiat::Usd),
                ),
            },
            Kind::Crypto(asset) => Feed {
                tmp: None,
                symbol: market::Instrument::CryptoInUsd(asset)
                    .yahoo_symbol()
                    .unwrap_or_default(),
                currency: QuoteCurrency::Fiat(Fiat::Usd),
            },
            Kind::Gold => {
                let mut tmp = market::PriceBook::new();
                if let Some(series) = valuation::gold_per_gram_series(book, display) {
                    tmp.insert(series);
                }
                Feed {
                    tmp: Some(tmp),
                    symbol: "GOLD".to_owned(),
                    currency: QuoteCurrency::Fiat(display),
                }
            }
            Kind::Fund => Feed {
                tmp: None,
                symbol: entry.code.clone(),
                currency: QuoteCurrency::Fiat(Fiat::Cny),
            },
            Kind::Followed => Feed {
                tmp: None,
                symbol: entry.code.clone(),
                currency: QuoteCurrency::Yahoo(
                    book.series(&entry.code)
                        .map_or("", |series| series.currency.as_str()),
                ),
            },
        }
    }

    /// 基金的价格来自记录净值。
    fn fund_detail(&self, entry: &Entry, cx: &Context<Self>) -> AnyElement {
        let prefs = self.preferences.read(cx);
        let hidden = prefs.amounts_hidden();
        let currency = prefs.currency().fiat();
        let ledger = self.ledger.read(cx).ledger();
        let Some(snapshot) = ledger.latest() else {
            return ui::caption(t!("quotes.no_fund_records"), cx).into_any_element();
        };
        let book = self.market.read(cx).book();
        let Some(fund) = valuation::fund_rows(snapshot, book, currency)
            .into_iter()
            .find(|row| row.code == entry.code)
        else {
            return ui::caption(t!("quotes.no_fund_records"), cx).into_any_element();
        };
        let navs = valuation::fund_nav_history(ledger, &entry.code);
        let point = self.quotes.point.and_then(|index| navs.get(index));
        let nav = point.map_or(fund.nav, |(_, nav)| *nav);
        let date = point.map(|(date, _)| *date).or(fund.nav_date);
        let change = navs
            .first()
            .and_then(|(_, first)| valuation::change(*first, nav).1);
        let show_nav = |nav: Decimal| {
            if hidden {
                format::HIDDEN.to_owned()
            } else {
                format::group_digits(&nav.normalize().to_string())
            }
        };
        let min = navs.iter().map(|(_, nav)| *nav).min();
        let max = navs.iter().map(|(_, nav)| *nav).max();
        let chart = if navs.len() >= 2
            && let Some((min, max)) = min.zip(max)
        {
            let count = navs.len();
            let height = 260.;
            let color = change.map_or(cx.theme().muted_foreground, |p| ui::change_color(p, cx));
            let low = min.to_f64().unwrap_or_default();
            let high = max.to_f64().unwrap_or_default();
            let scale = format::NiceScale::new(low, high, 5);
            let plot = div().w_full().h(px(height)).child(
                AreaChart::new(navs)
                    .id("quote-fund-plot")
                    .x(|(date, _)| SharedString::from(date.to_string()))
                    .y(|(_, nav)| nav.to_f64().unwrap_or_default())
                    .stroke(color)
                    .fill(color.opacity(0.15))
                    .linear()
                    .y_domain(scale.low, scale.high)
                    .y_tick_count(scale.count())
                    .y_axis(false)
                    .point_count(count)
                    .tick_margin((count / 6).max(1))
                    .interactive(false)
                    .appear_key(entry.code.clone())
                    .accessibility_label(t!("quotes.fund_chart")),
            );
            h_flex()
                .id("quote-fund-chart")
                .test_support()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.quote_scrub(plot, count, px(0.), cx)),
                )
                .when(!hidden, |chart| {
                    chart.child(
                        value_axis(
                            scale.low,
                            scale.high,
                            height,
                            &scale.ticks(),
                            scale.step,
                            axis_label,
                        )
                        .text_color(cx.theme().muted_foreground),
                    )
                })
                .into_any_element()
        } else {
            ui::caption(t!("analysis.too_few"), cx).into_any_element()
        };
        let money = |amount: Option<Decimal>| {
            amount.map_or("—".to_owned(), |amount| {
                ui::money(amount, currency, hidden)
            })
        };
        let cost_in_cny = fund.cost.and_then(|cost| {
            valuation::convert(
                book,
                snapshot.date(),
                valuation::Basis::Latest,
                cost,
                currency,
                Fiat::Cny,
            )
        });
        let percent = fund
            .cost
            .zip(fund.value)
            .and_then(|(cost, value)| valuation::change(cost, value).1);
        v_flex()
            .id("quote-fund")
            .test_support()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(ui::asset_avatar(
                                entry.class(),
                                &entry.code,
                                &entry.title,
                                cx,
                            ))
                            .child(ui::asset_title(
                                entry.title.clone(),
                                ui::caption(entry.subtitle.clone(), cx),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(ui::display(show_nav(nav)))
                            .child(ui::info_tip("quote-fund-info", t!("quotes.fund_info"))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(ui::caption(
                                date.map_or_else(
                                    || t!("assets.fund.nav"),
                                    |date| t!("assets.fund.nav_date", date = date),
                                ),
                                cx,
                            ))
                            .children(change.map(|p| ui::change_percent(p, cx))),
                    ),
            )
            .child(chart)
            .child(
                ui::card(cx)
                    .id("quote-fund-holding")
                    .test_support()
                    .child(ui::section_header(
                        t!("quotes.my_holding"),
                        None,
                        Some(self.quote_asset_button(entry.code.clone(), cx)),
                        cx,
                    ))
                    .child(ui::stat_grid(
                        2,
                        [
                            ui::stat(
                                t!("quotes.units"),
                                if hidden {
                                    format::HIDDEN.to_owned()
                                } else {
                                    format::group_digits(&fund.units.normalize().to_string())
                                },
                                cx,
                            ),
                            ui::stat(t!("quotes.market_value"), money(fund.value), cx),
                            ui::stat(
                                t!("quotes.cost"),
                                cost_in_cny.map_or("—".to_owned(), |cost| {
                                    ui::money(cost, Fiat::Cny, hidden)
                                }),
                                cx,
                            ),
                            h_flex()
                                .gap_2()
                                .justify_between()
                                .child(ui::caption(t!("assets.column.pnl"), cx))
                                .child(fund.profit().map_or_else(
                                    || ui::number("—"),
                                    |p| ui::pnl(p, percent, currency, hidden, cx),
                                )),
                        ],
                    )),
            )
            .when_some(min.zip(max), |column, (min, max)| {
                column.child(ui::stat_grid(
                    2,
                    [
                        ui::stat(t!("quotes.stat.span_high"), show_nav(max), cx),
                        ui::stat(t!("quotes.stat.span_low"), show_nav(min), cx),
                    ],
                ))
            })
            .into_any_element()
    }
}

/// 一项行情的数据来源。
struct Feed<'a> {
    /// 现算出来的行情簿（黄金）；没有就用真实的。
    tmp: Option<market::PriceBook>,
    symbol: String,
    currency: QuoteCurrency<'a>,
}

impl Feed<'_> {
    fn book<'a>(&'a self, real: &'a market::PriceBook) -> &'a market::PriceBook {
        self.tmp.as_ref().unwrap_or(real)
    }
}

#[derive(Clone, Copy)]
enum QuoteCurrency<'a> {
    Fiat(Fiat),
    Yahoo(&'a str),
}

impl QuoteCurrency<'_> {
    fn format(self, value: Decimal) -> String {
        match self {
            Self::Fiat(currency) => money_text(value, currency),
            Self::Yahoo(code) => {
                let amount = format::group_digits(&value.round_dp(8).normalize().to_string());
                if code.is_empty() {
                    amount
                } else {
                    format!("{amount} {code}")
                }
            }
        }
    }

    fn change(self, value: Decimal, percent: Option<Decimal>, cx: &gpui_kit::App) -> gpui_kit::Div {
        if let Self::Fiat(currency) = self {
            return ui::change(value, percent, currency, false, cx);
        }
        let sign = if value.is_sign_positive() && !value.is_zero() {
            "+"
        } else {
            ""
        };
        h_flex()
            .gap_2()
            .items_baseline()
            .child(
                ui::number(format!("{sign}{}", self.format(value)))
                    .text_color(ui::change_color(value, cx)),
            )
            .children(percent.map(|percent| ui::change_percent(percent, cx)))
    }
}

pub(crate) fn money_text(value: Decimal, currency: Fiat) -> String {
    if value.abs() >= Decimal::ONE {
        ui::money(value, currency, false)
    } else {
        format!("{} {}", ui::price_text(value), currency.code())
    }
}

/// 纵坐标刻度的文字。小数位数按刻度间隔取，保证相邻刻度看得出区别。
fn axis_label(value: f64, step: f64) -> String {
    let decimals = if step.abs() >= 10.0 && step.is_finite() {
        0
    } else if step.abs() > f64::EPSILON && step.is_finite() {
        ((-step.abs().log10()).ceil().max(0.0) as usize + 1).clamp(2, 6)
    } else {
        2
    };
    format::group_digits(&format!("{value:.decimals$}"))
}

/// 图右侧（或左侧）的一列纵坐标。纵向比例是 `low` 到 `high`，`high` 在距顶部 10 像素处，
/// `low` 在绘图区底部（图高减去横坐标留的 18 像素）；`ticks` 按各自数值落到对应高度。
pub(crate) fn value_axis(
    low: f64,
    high: f64,
    chart_height: f32,
    ticks: &[f64],
    step: f64,
    tick: impl Fn(f64, f64) -> String,
) -> gpui_kit::Div {
    const TOP: f32 = 10.0;
    const AXIS_GAP: f32 = 18.0;
    let plot_height = chart_height - AXIS_GAP;
    let span = high - low;
    let mut column = div().relative().w(px(64.)).h_full().flex_shrink_0();
    for value in ticks {
        let ratio = if span.abs() > f64::EPSILON {
            ((high - value) / span) as f32
        } else {
            0.5
        };
        let y = TOP + (plot_height - TOP) * ratio;
        column = column.child(
            div()
                .absolute()
                .top(px(y - 6.))
                .right_1()
                .text_xs()
                .child(tick(*value, step)),
        );
    }
    column
}
