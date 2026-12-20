use rust_i18n::t;
use std::time::Duration;

use chrono::Local;
use gpui_kit::AppContext as _;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Collapsible, Disableable as _, IconName, Side, Sizable as _, Theme,
    ThemeMode, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    kbd::Kbd,
    sidebar::{Sidebar, SidebarItem, SidebarMenuItem},
    status_bar::StatusBar,
    tag::Tag,
    v_flex,
};
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{
    App, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, prelude::FluentBuilder as _, px,
};

use crate::actions::{
    CONTEXT, CycleAppearance, ExportBackup, ImportBackup, NewSnapshot, NextAccount, OpenPalette,
    PreviousAccount, Quit, RefreshMarket, SaveSnapshot, ShowAnalysis, ShowAssets, ShowGifts,
    ShowItems, ShowLiabilities, ShowOverview, ShowQuotes, ShowRecords, ShowSavings, ShowSettings,
    TogglePrivacy,
};
use crate::ledger_model::{DataSource, LedgerEvent, LedgerModel};
use crate::market_service::{MarketService, MarketStatus};
use crate::navigation::Destination;
use crate::preferences::{Appearance, Preferences, PreferencesEvent};
use crate::ui;

#[derive(Clone)]
struct NavigationItem {
    item: SidebarMenuItem,
    id: &'static str,
    collapsed: bool,
    separator: bool,
    selected: bool,
}

impl Collapsible for NavigationItem {
    fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed |= collapsed;
        self
    }
}

impl SidebarItem for NavigationItem {
    fn render(
        self,
        _: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        v_flex()
            .group(self.id)
            .when(self.separator, |row| {
                row.mt_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
            })
            .child(
                div()
                    .relative()
                    .child(
                        self.item
                            .collapsed(self.collapsed)
                            .render(self.id, window, cx),
                    )
                    .when(self.selected, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(8.))
                                .w(px(3.))
                                .h_5()
                                .rounded_full()
                                .bg(cx.theme().primary),
                        )
                    }),
            )
    }
}

/// 主窗口：标题栏、侧栏、工作区、状态栏。
pub struct Shell {
    pub(crate) destination: Destination,
    navigation_collapsed: bool,
    pub(crate) preferences: Entity<Preferences>,
    pub(crate) statement_preview: Option<Entity<crate::statement_preview::StatementPreview>>,
    pub(crate) ledger: Entity<LedgerModel>,
    pub(crate) market: Entity<MarketService>,
    pub(crate) dismissed_attention: Vec<crate::overview::AttentionKind>,
    pub(crate) range: crate::overview::TrendRange,
    pub(crate) overview_point: Option<usize>,
    pub(crate) assets: crate::assets::AssetsState,
    pub(crate) editor: Option<crate::editor::Editor>,
    pub(crate) gold_price: Entity<InputState>,
    pub(crate) trends: crate::trends::TrendsState,
    pub(crate) tools: crate::tools::ToolsState,
    pub(crate) ai: Option<crate::ai_import::AiImport>,
    pub(crate) quotes: crate::quotes::QuotesState,
    pub(crate) update_status: crate::update::UpdateStatus,
    pub(crate) update_task: Option<gpui_kit::Task<()>>,
    pub(crate) daily_backup: crate::daily_backup::DailyBackup,
    _clock: gpui_kit::Task<()>,
    pub(crate) search: Entity<InputState>,
    pub(crate) quote_search: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    /// 每秒一次：加密货币本地 0 点后刷新行情；跨日时重绘并同步通知。
    pub(crate) fn start_clock(cx: &mut Context<Self>) -> gpui_kit::Task<()> {
        cx.spawn(async move |this, cx| {
            let mut date = Local::now().date_naive();
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let now = Local::now();
                if this
                    .update(cx, |this, cx| {
                        if this.market.read(cx).crypto_day_changed(now) {
                            this.refresh_market(false, cx);
                        }
                        if date != now.date_naive() {
                            date = now.date_naive();
                            this.run_daily_backup(cx);
                            this.sync_notices(cx);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        #[cfg(target_os = "macos")]
        window.set_native_titlebar_visibility(false);

        let preferences = Preferences::global(cx);
        let ledger = LedgerModel::global(cx);
        let market = MarketService::global(cx);
        let preferences_subscription =
            cx.subscribe_in(&preferences, window, |this, _, event, window, cx| {
                match event {
                    PreferencesEvent::AppearanceChanged => apply_appearance(window, cx),
                    // 计价货币变了，要用到的汇率也变了。
                    PreferencesEvent::CurrencyChanged => this.refresh_market(false, cx),
                    PreferencesEvent::PrivacyChanged => {
                        this.editor_privacy_changed(window, cx);
                        let _ = window;
                    }
                    PreferencesEvent::OptionsChanged => {}
                    PreferencesEvent::LanguageChanged => this.language_changed(window, cx),
                }
                cx.notify();
            });
        // 账本换了（导入、演示、清空），需要的行情也跟着变。
        let ledger_subscription = cx.subscribe(&ledger, |this, _, _: &LedgerEvent, cx| {
            // 账本被换掉（导入、清空、演示）或刚保存，草稿已经没有意义。
            this.editor = None;
            this.update_statement_preview(cx);
            this.sync_tools_demo(cx);
            this.refresh_market(false, cx);
            this.sync_notices(cx);
            cx.notify();
        });
        let market_subscription = cx.observe(&market, |this, _, cx| {
            this.sync_notices(cx);
            cx.notify()
        });
        let tools_subscription = cx.observe(
            &crate::tools_model::ToolsModel::global(cx),
            |this, _, cx| {
                this.sync_notices(cx);
                cx.notify()
            },
        );
        let notices_subscription = cx.observe(
            &crate::notices_model::NoticesModel::global(cx),
            |_, _, cx| cx.notify(),
        );
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("assets.search.placeholder")));
        let quote_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("quotes.search.placeholder")));
        // 边输入边搜 Yahoo Finance；回车关注第一条搜索结果。
        let quote_search_subscription = cx.subscribe_in(
            &quote_search,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    this.market
                        .update(cx, |market, cx| market.search_symbols(&query, cx));
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.follow_first_search_result(window, cx),
                _ => {}
            },
        );
        let gold_price = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("quotes.gold_price.placeholder")));
        let gold_subscription = cx.subscribe(&gold_price, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let search_subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        // 关窗口时同样先确认没保存的改动。
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(shell) = closing.upgrade() else {
                return true;
            };
            if !shell.read(cx).has_unsaved_snapshot() {
                return true;
            }
            shell.update(cx, |shell, cx| {
                shell.guard_unsaved(window, cx, |_, window, _| window.remove_window())
            });
            false
        });
        // 离开应用时自动遮挡金额。
        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            let preferences = this.preferences.read(cx);
            if !window.is_window_active() && preferences.hide_on_blur() {
                this.set_hidden(true, cx);
            }
        });
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            if this.preferences.read(cx).appearance() == Appearance::System {
                Theme::sync_system_appearance(Some(window), cx);
            }
        });
        apply_appearance(window, cx);

        // 快捷键只在焦点路径上的 key context 里生效，所以窗口打开时让外壳持有焦点。
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);

        let mut shell = Self {
            destination: Destination::Overview,
            navigation_collapsed: false,
            preferences,
            statement_preview: None,
            ledger,
            market,
            dismissed_attention: Vec::new(),
            range: crate::overview::TrendRange::default(),
            overview_point: None,
            assets: crate::assets::AssetsState::new(cx),
            editor: None,
            trends: Default::default(),
            tools: crate::tools::ToolsState::new(window, cx),
            ai: None,
            quotes: Default::default(),
            update_status: crate::update::UpdateStatus::Idle,
            update_task: None,
            daily_backup: crate::daily_backup::DailyBackup::load(cx),
            _clock: Self::start_clock(cx),
            gold_price,
            search,
            quote_search,
            focus_handle,
            _subscriptions: vec![
                preferences_subscription,
                ledger_subscription,
                market_subscription,
                tools_subscription,
                notices_subscription,
                search_subscription,
                quote_search_subscription,
                gold_subscription,
                activation_subscription,
                appearance_subscription,
            ],
        };
        shell.run_daily_backup(cx);
        shell.refresh_market(false, cx);
        shell.sync_tools_demo(cx);
        shell.sync_notices(cx);
        shell
    }

    /// 刷新估值和关注列表。`force` 表示用户主动刷新。
    pub fn refresh_market(&mut self, force: bool, cx: &mut Context<Self>) {
        let ledger = self.ledger.read(cx).ledger().clone();
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        // 关注的行情取近五年，对比基准从第一期记录前开始取。
        let today = Local::now().date_naive();
        let mut extra: Vec<market::Need> = preferences
            .followed_quotes()
            .iter()
            .map(|quote| market::Need {
                symbol: quote.symbol.clone(),
                from: today - chrono::Duration::days(1830),
                to: today,
            })
            .collect();
        if let (Some(symbol), Some(first)) = (preferences.benchmark(), ledger.snapshots().first()) {
            extra.push(market::Need {
                symbol: symbol.to_owned(),
                from: first.date() - chrono::Duration::days(market::MAX_FALLBACK_DAYS),
                to: today,
            });
        }
        self.market.update(cx, |market, cx| {
            market.refresh_with(&ledger, currency, &extra, force, cx)
        });
        self.refresh_quote_intraday(true, cx);
    }

    pub fn destination(&self) -> Destination {
        self.destination
    }

    pub fn show(&mut self, destination: Destination, cx: &mut Context<Self>) {
        if self.destination != destination {
            self.destination = destination;
            self.update_statement_preview(cx);
            self.overview_point = None;
            self.quotes.point = None;
            if destination == Destination::Quotes {
                if !self.preferences.read(cx).followed_quotes().is_empty() {
                    self.refresh_market(false, cx);
                }
                self.load_quote_history(cx);
            }
            cx.notify();
        }
    }

    fn update_statement_preview(&mut self, cx: &mut Context<Self>) {
        self.statement_preview = (self.destination == Destination::Statement).then(|| {
            let statement = self.build_statement(cx);
            cx.new(|cx| crate::statement_preview::StatementPreview::new(statement, cx))
        });
    }

    /// 切换隐私模式。要显示金额、又开了解锁验证时，先验证身份。
    pub fn toggle_privacy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preferences = self.preferences.read(cx);
        let hidden = preferences.amounts_hidden();
        let authenticator = crate::platform::authenticator(cx);
        if hidden && preferences.require_auth() && authenticator.available() {
            cx.spawn_in(window, async move |this, cx| {
                let verified = cx
                    .background_spawn(
                        async move { authenticator.verify(&t!("privacy.show_amounts")) },
                    )
                    .await;
                this.update_in(cx, |this, window, cx| {
                    if verified {
                        this.set_hidden(false, cx);
                    } else {
                        window.push_notification(
                            Notification::warning(t!("privacy.verify_failed")),
                            cx,
                        );
                    }
                })
                .ok();
            })
            .detach();
        } else {
            self.set_hidden(!hidden, cx);
        }
    }

    fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        self.preferences.update(cx, |preferences, cx| {
            preferences.set_amounts_hidden(hidden, cx)
        });
    }

    pub(crate) fn cycle_appearance(&mut self, cx: &mut Context<Self>) {
        self.preferences.update(cx, |preferences, cx| {
            let next = preferences.appearance().next();
            preferences.set_appearance(next, cx);
        });
    }

    fn menu_item(&self, destination: Destination, cx: &mut Context<Self>) -> NavigationItem {
        let id = destination.nav_id();
        let key = match destination {
            Destination::Overview => Some("1"),
            Destination::Assets => Some("2"),
            Destination::Quotes => Some("3"),
            Destination::Analysis => Some("4"),
            Destination::Records => Some("5"),
            Destination::Savings => Some("6"),
            Destination::Items => Some("7"),
            Destination::Liabilities => Some("8"),
            Destination::Gifts => Some("9"),
            Destination::CashFlow => None,
            Destination::Statement => None,
            Destination::Settings => Some(","),
        };
        let item = SidebarMenuItem::new(destination.label())
            .when_some(key, |item, key| {
                item.suffix(move |_, cx| {
                    let modifier = if cfg!(target_os = "macos") {
                        "⌘"
                    } else {
                        "Ctrl+"
                    };
                    div()
                        .opacity(0.)
                        .group_hover(id, |style| style.opacity(1.))
                        .child(
                            Kbd::label(format!("{modifier}{key}"))
                                .appearance(false)
                                .text_color(cx.theme().muted_foreground),
                        )
                })
            })
            .icon(destination.icon())
            .text_sm()
            .min_h(px(36.))
            .px_3()
            .active(self.destination == destination)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.navigate(destination, window, cx);
                if destination == Destination::Assets && this.destination == destination {
                    this.assets.focus(window, cx);
                }
            }));
        NavigationItem {
            item,
            id,
            collapsed: self.navigation_collapsed,
            separator: false,
            selected: self.destination == destination,
        }
    }

    /// 「记录」下面的「新建记录」：和其他项一样是侧栏里的一行，点开后编辑页占满主区域。
    fn new_record_item(&self, cx: &mut Context<Self>) -> NavigationItem {
        let id = "nav-new-snapshot";
        let item = SidebarMenuItem::new(t!("nav.new"))
            .suffix(move |_, cx| {
                let modifier = if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl+"
                };
                div()
                    .opacity(0.)
                    .group_hover(id, |style| style.opacity(1.))
                    .child(
                        Kbd::label(format!("{modifier}N"))
                            .appearance(false)
                            .text_color(cx.theme().muted_foreground),
                    )
            })
            .icon(IconName::Plus)
            .text_sm()
            .min_h(px(36.))
            .px_3()
            .on_click(cx.listener(|this, _, window, cx| this.new_snapshot(window, cx)));
        NavigationItem {
            item,
            id,
            collapsed: self.navigation_collapsed,
            separator: false,
            selected: false,
        }
    }

    fn navigation_items(&self, cx: &mut Context<Self>) -> Vec<NavigationItem> {
        let mut items: Vec<NavigationItem> = Destination::MAIN
            .into_iter()
            .map(|destination| self.menu_item(destination, cx))
            .collect();
        items.push(self.new_record_item(cx));
        for (index, tool) in Destination::TOOLS.into_iter().enumerate() {
            let mut entry = self.menu_item(tool, cx);
            // 四个工具和上面的主页面之间隔一条线。
            entry.separator = index == 0;
            items.push(entry);
        }
        let mut statement = self.menu_item(Destination::Statement, cx);
        statement.separator = true;
        items.push(statement);
        items.push(self.menu_item(Destination::Settings, cx));
        items
    }

    pub(crate) fn privacy_button(&self, compact: bool, cx: &Context<Self>) -> Button {
        let hidden = self.preferences.read(cx).amounts_hidden();
        let (icon, label) = if hidden {
            (IconName::EyeOff, t!("privacy.show_amounts"))
        } else {
            (IconName::Eye, t!("privacy.hide_amounts"))
        };
        Button::new("sidebar-privacy")
            .ghost()
            .h_8()
            .px_3()
            .rounded_lg()
            .icon(icon)
            .when(!compact, |button| button.label(label.clone()))
            .accessibility_label(label.clone())
            .tooltip_with_action(label, &TogglePrivacy, Some(CONTEXT))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_privacy(window, cx)))
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> TitleBar {
        let bar = h_flex().w_full().pr_2();
        #[cfg(target_os = "macos")]
        let bar = bar
            .pl_2()
            .justify_between()
            .child(self.macos_window_controls(window, cx));
        #[cfg(not(target_os = "macos"))]
        let bar = {
            let _ = (window, cx);
            bar.justify_end()
        };

        TitleBar::new()
            .when(cfg!(target_os = "macos"), |title| title.pl_0())
            .child(bar)
    }

    #[cfg(target_os = "macos")]
    fn macos_window_controls(&self, window: &Window, cx: &Context<Self>) -> gpui_kit::Div {
        const GROUP: &str = "macos-window-controls";
        let theme = cx.theme();
        let glyph = if theme.is_dark() {
            theme.background
        } else {
            theme.foreground
        };
        let button = |id, label: std::borrow::Cow<'static, str>, icon, color| {
            Button::new(id)
                .ghost()
                .xsmall()
                .compact()
                .size_6()
                .accessibility_label(label.clone())
                .tooltip(label)
                .child(
                    h_flex()
                        .size(px(14.))
                        .justify_center()
                        .rounded_full()
                        .bg(color)
                        .child(
                            div()
                                .opacity(0.)
                                .group_hover(GROUP, |style| style.opacity(1.))
                                .child(
                                    gpui_kit::component::Icon::new(icon)
                                        .size(px(10.))
                                        .text_color(glyph),
                                ),
                        ),
                )
        };
        let fullscreen = window.is_fullscreen();
        h_flex()
            .group(GROUP)
            .child(
                button(
                    "window-close",
                    t!("window.close"),
                    IconName::Close,
                    theme.danger,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.guard_unsaved(window, cx, |_, window, _| window.remove_window());
                })),
            )
            .child(
                button(
                    "window-minimize",
                    t!("window.minimize"),
                    IconName::WindowMinimize,
                    theme.warning,
                )
                .disabled(fullscreen || !window.is_minimizable())
                .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                button(
                    "window-zoom",
                    if fullscreen {
                        t!("window.exit_fullscreen")
                    } else {
                        t!("window.enter_fullscreen")
                    },
                    if fullscreen {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    },
                    theme.success,
                )
                .on_click(|_, window, _| {
                    if window.modifiers().alt && !window.is_fullscreen() {
                        window.zoom_window();
                    } else {
                        window.toggle_fullscreen();
                    }
                }),
            )
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> StatusBar {
        let ledger = self.ledger.read(cx);
        let snapshots = ledger.ledger().snapshots();
        let has_records = !snapshots.is_empty();
        let status = snapshots.last().map_or_else(
            || t!("status.no_records").to_string(),
            |latest| {
                t!(
                    "status.records",
                    count = snapshots.len(),
                    date = latest.date().format("%m-%d")
                )
                .to_string()
            },
        );
        let in_demo = ledger.source() == DataSource::Demo;
        let problem = ledger.problem().map(str::to_owned);

        let market = self.market.read(cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (label, color, detail) = match market.status() {
            MarketStatus::Idle => (
                t!("status.online").to_string(),
                muted,
                t!("status.market_idle").to_string(),
            ),
            MarketStatus::Refreshing => (
                t!("status.online").to_string(),
                muted,
                t!("status.market_refreshing").to_string(),
            ),
            MarketStatus::UpToDate => (
                t!("status.online").to_string(),
                theme.success,
                t!("status.market_cached").to_string(),
            ),
            MarketStatus::Updated {
                at,
                failed,
                offline,
            } => {
                let time = at.with_timezone(&chrono::Local).format("%H:%M");
                let failed = failed.join(&t!("common.list_separator"));
                let (color, detail) = if failed.is_empty() {
                    (theme.success, t!("status.market_updated").to_string())
                } else if *offline {
                    (
                        muted,
                        t!("status.market_offline", symbols = failed).to_string(),
                    )
                } else {
                    (
                        theme.warning,
                        t!("status.market_failed", symbols = failed).to_string(),
                    )
                };
                // 在线时直接写出行情更新到几点，一眼看出数据新不新。
                let label = if *offline {
                    t!("status.offline").to_string()
                } else {
                    t!("status.online_at", time = time).to_string()
                };
                (
                    label,
                    color,
                    t!("status.market_updated_at", detail = detail, time = time).to_string(),
                )
            }
        };
        let refreshing = market.is_refreshing();
        let accessible = format!("{label} · {detail}");
        let tooltip = if has_records && !refreshing {
            t!("status.refresh_tooltip", detail = detail).to_string()
        } else {
            detail
        };
        let refresh = Button::new("refresh-market")
            .ghost()
            .xsmall()
            .loading(refreshing)
            .disabled(!has_records)
            .accessibility_label(accessible)
            .tooltip_with_action(tooltip, &RefreshMarket, Some(CONTEXT))
            .when(!refreshing, |button| {
                button.child(div().size_1p5().rounded_full().bg(color))
            })
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| this.refresh_market(true, cx)));

        StatusBar::new()
            .left(refresh)
            .when_some(
                match &self.update_status {
                    crate::update::UpdateStatus::Available {
                        version,
                        supported: true,
                        ..
                    } => Some(version.clone()),
                    _ => None,
                },
                |bar, version| {
                    bar.right(
                        Button::new("update-available")
                            .ghost()
                            .xsmall()
                            .label(t!("update.available", version = version))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.navigate(Destination::Settings, window, cx)
                            })),
                    )
                },
            )
            .when_some(problem, |bar, problem| {
                bar.left(
                    h_flex()
                        .gap_1()
                        .child(t!("status.storage_problem"))
                        .child(ui::info_tip(
                            "storage-problem",
                            t!("status.storage_problem.detail", problem = problem),
                        )),
                )
            })
            .right(self.notification_bell(cx))
            .right(ui::caption(status, cx))
            .when(in_demo, |bar| {
                bar.right(Tag::secondary().xsmall().child(t!("status.demo")))
                    .right(
                        Button::new("exit-demo")
                            .ghost()
                            .xsmall()
                            .label(t!("status.exit_demo"))
                            .on_click(cx.listener(|this, _, _, cx| this.exit_demo(cx))),
                    )
            })
    }
}

impl Shell {
    /// 换了界面语言：组件和页面在重绘时重新取文案，这里只更新缓存在输入框里的占位符。
    fn language_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, placeholder) in [
            (&self.search, t!("assets.search.placeholder")),
            (&self.quote_search, t!("quotes.search.placeholder")),
            (&self.gold_price, t!("quotes.gold_price.placeholder")),
        ] {
            input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }
        self.update_statement_preview(cx);
    }
}

fn apply_appearance(window: &mut Window, cx: &mut gpui_kit::App) {
    match Preferences::global(cx).read(cx).appearance() {
        Appearance::System => Theme::sync_system_appearance(Some(window), cx),
        Appearance::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.navigation_collapsed;
        let (icon, label) = if collapsed {
            (IconName::PanelLeftOpen, t!("nav.expand"))
        } else {
            (IconName::PanelLeftClose, t!("nav.collapse"))
        };
        let collapse = Button::new("navigation-collapse")
            .ghost()
            .small()
            .icon(icon)
            .accessibility_label(label.clone())
            .tooltip(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.navigation_collapsed = !this.navigation_collapsed;
                cx.notify();
            }));
        let privacy = self.privacy_button(collapsed, cx);
        let footer = if collapsed {
            v_flex()
                .w_full()
                .items_center()
                .gap_1()
                .child(collapse)
                .child(privacy)
        } else {
            h_flex()
                .w_full()
                .justify_between()
                .child(privacy)
                .child(collapse)
        };
        let items = self.navigation_items(cx);
        let navigation = Sidebar::new("navigation")
            .side(Side::Left)
            .collapsible(false)
            .w(px(if collapsed { 60. } else { 208. }))
            .footer(footer)
            .children(items);
        let title_bar = self.title_bar(window, cx);
        let status_bar = self.status_bar(cx);

        v_flex()
            .size_full()
            .id("workbench")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // 编辑器里有没保存的改动时，退出前先确认。
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                this.guard_unsaved(window, cx, |_, _, cx| cx.quit())
            }))
            .on_action(cx.listener(|this, _: &ShowOverview, window, cx| {
                this.navigate(Destination::Overview, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowAssets, window, cx| {
                this.navigate(Destination::Assets, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &crate::assets::SearchAssets, window, cx| {
                    this.focus_asset_search(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &ShowAnalysis, window, cx| {
                this.navigate(Destination::Analysis, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowRecords, window, cx| {
                this.navigate(Destination::Records, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowQuotes, window, cx| {
                this.navigate(Destination::Quotes, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSavings, window, cx| {
                this.navigate(Destination::Savings, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowItems, window, cx| {
                this.navigate(Destination::Items, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowLiabilities, window, cx| {
                this.navigate(Destination::Liabilities, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowGifts, window, cx| {
                this.navigate(Destination::Gifts, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.navigate(Destination::Settings, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &TogglePrivacy, window, cx| this.toggle_privacy(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CycleAppearance, _, cx| this.cycle_appearance(cx)))
            .on_action(cx.listener(|this, _: &RefreshMarket, _, cx| this.refresh_market(true, cx)))
            .on_action(
                cx.listener(|this, _: &NewSnapshot, window, cx| this.new_snapshot(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenPalette, window, cx| this.open_palette(window, cx)),
            )
            .on_action(cx.listener(|this, _: &SaveSnapshot, window, cx| {
                if this.is_editing() {
                    this.save_editor(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &NextAccount, window, cx| {
                this.step_editor_account(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousAccount, window, cx| {
                this.step_editor_account(-1, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ImportBackup, window, cx| this.import_backup(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ExportBackup, window, cx| this.export_backup(window, cx)),
            )
            .child(title_bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(!self.is_editing(), |row| row.child(navigation))
                    .child(
                        div()
                            .id("page")
                            .role(Role::Main)
                            .aria_label(self.destination.label())
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(1200.))
                                    .h_full()
                                    .child(self.page(window, cx)),
                            ),
                    ),
            )
            .child(status_bar)
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
