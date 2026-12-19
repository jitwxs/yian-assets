use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions, px, size,
};
use market::{Bar, FetchError, Fetcher, Need, Quote, SearchResult, Series};
use rust_decimal::Decimal;
use store::Store;
use workbench::{
    Appearance, DataSource, Destination, ImportError, LedgerModel, MarketService, MarketStatus,
    Preferences, Shell, Storage,
};

/// 演示账本按中文建；测试里的断言用中文名字。
fn demo_ledger() -> ledger::Ledger {
    rust_i18n::set_locale("zh-CN");
    ledger::demo::ledger()
}

/// 只有这本账本的整库备份。
fn full_backup(ledger: &ledger::Ledger) -> String {
    let mut store = Store::open_in_memory().unwrap();
    store.replace_ledger(ledger).unwrap();
    store.export_full_json().unwrap()
}

/// 演示数据里的订阅，去掉了信用卡引用，可以单独加进负债。
fn demo_subscriptions(today: chrono::NaiveDate) -> Vec<tools::Liability> {
    tools::demo::collection(today, &[])
        .liabilities
        .into_iter()
        .filter_map(|stored| match stored.value {
            tools::Liability::Recurring(mut recurring)
                if recurring.category == tools::Category::Subscription =>
            {
                recurring.card = None;
                Some(tools::Liability::Recurring(recurring))
            }
            _ => None,
        })
        .collect()
}

/// 负债里的定期支出条数。
fn recurring_count(data: &tools::Collection) -> usize {
    data.liabilities
        .iter()
        .filter(|stored| matches!(stored.value, tools::Liability::Recurring(_)))
        .count()
}

#[test]
fn appearance_cycle_returns_to_start() {
    let start = Appearance::System;
    assert_eq!(start.next().next().next(), start);
}

fn open_shell(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<Shell>) {
    open_shell_with(cx, Storage::in_memory(None))
}

fn open_shell_with(
    cx: &mut TestAppContext,
    storage: Storage,
) -> (gpui_kit::AnyWindowHandle, Entity<Shell>) {
    open_shell_with_market(cx, storage, Arc::new(Offline))
}

/// 没有网络：每次请求都失败。
struct Offline;

impl Fetcher for Offline {
    fn fetch(&self, _: &Need) -> Result<Series, FetchError> {
        Err(FetchError::Network("测试里没有网络".to_owned()))
    }
}

/// 假行情：每个品种每天一根平的日线，并记录被请求了多少次。
struct Flat {
    closes: HashMap<&'static str, &'static str>,
    calls: Arc<AtomicUsize>,
}

impl Fetcher for Flat {
    fn fetch(&self, need: &Need) -> Result<Series, FetchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let close: Decimal = self
            .closes
            .get(need.symbol.as_str())
            .ok_or_else(|| FetchError::NotFound(need.symbol.clone()))?
            .parse()
            .unwrap();
        let mut bars = Vec::new();
        let mut date = need.from;
        while date <= need.to {
            bars.push(Bar {
                date,
                open: close,
                high: close,
                low: close,
                close,
            });
            date = date.succ_opt().unwrap();
        }
        Ok(Series {
            symbol: need.symbol.clone(),
            currency: "X".to_owned(),
            bars,
            events: Vec::new(),
            quote: (need.symbol == "BTC-USD").then(|| Quote {
                price: close,
                as_of: chrono::Utc::now(),
            }),
        })
    }

    fn fetch_crypto_open(
        &self,
        symbol: &str,
        start: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<Quote>, FetchError> {
        Ok((symbol == "BTC-USD").then_some(Quote {
            price: Decimal::from(40000),
            as_of: start,
        }))
    }

    fn search(&self, query: &str) -> Result<Vec<SearchResult>, FetchError> {
        let query = query.to_uppercase();
        let mut symbols: Vec<_> = self
            .closes
            .keys()
            .filter(|symbol| symbol.contains(&query))
            .collect();
        symbols.sort();
        Ok(symbols
            .into_iter()
            .map(|symbol| SearchResult {
                symbol: (*symbol).to_owned(),
                name: if *symbol == "CNY=X" {
                    "USD/CNY"
                } else {
                    symbol
                }
                .to_owned(),
                kind: "Currency".to_owned(),
                exchange: "CCY".to_owned(),
            })
            .collect())
    }
}

fn open_shell_with_market(
    cx: &mut TestAppContext,
    storage: Storage,
    fetcher: Arc<dyn Fetcher>,
) -> (gpui_kit::AnyWindowHandle, Entity<Shell>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        workbench::init_with(cx, storage, fetcher);
    });
    let (handle, shell) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1200.), px(780.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Shell::new(window, cx)),
        )
        .expect("open test window")
    });
    (handle, shell)
}

#[gpui_kit::test]
fn shortcuts_switch_destination(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("page").label(), Some("总览"));

        for (key, label) in [
            (workbench::shortcut!("2"), "资产"),
            (workbench::shortcut!("3"), "行情"),
            (workbench::shortcut!("4"), "分析"),
            (workbench::shortcut!("5"), "记录"),
            (workbench::shortcut!("6"), "攒钱"),
            (workbench::shortcut!("7"), "物品"),
            (workbench::shortcut!("8"), "负债"),
            (workbench::shortcut!("9"), "礼金"),
        ] {
            window.press(key, cx);
            assert_eq!(window.find("page").label(), Some(label));
        }
        window.press(workbench::shortcut!(","), cx);
        assert_eq!(window.find("page").label(), Some("设置"));
    })
    .unwrap();

    cx.update(|cx| assert_eq!(shell.read(cx).destination(), Destination::Settings));
}

#[gpui_kit::test]
fn the_sidebar_collapses_to_icon_width_and_keeps_navigation_operable(cx: &mut TestAppContext) {
    let (handle, _) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let initial = window.find("page").bounds().left();
        window.click("navigation-collapse", cx);
        window.render_frame(cx);
        assert_eq!(initial - window.find("page").bounds().left(), px(148.));
        assert_eq!(
            window.find("navigation-collapse").label(),
            Some("展开侧边栏")
        );
        window.press(workbench::shortcut!("3"), cx);
        window.render_frame(cx);
        assert_eq!(window.find("page").label(), Some("行情"));
        window.click("navigation-collapse", cx);
        window.render_frame(cx);
        assert_eq!(window.find("page").bounds().left(), initial);
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_bottom_sidebar_privacy_switch_applies_across_pages(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    let preferences = cx.update(|cx| Preferences::global(cx));
    cx.update(|cx| assert!(preferences.read(cx).amounts_hidden()));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("hero-privacy").is_none());
        assert_eq!(window.find("sidebar-privacy").label(), Some("显示金额"));
        window.click("sidebar-privacy", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(!preferences.read(cx).amounts_hidden()));

    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        assert!(window.try_find("assets-privacy").is_none());
        assert_eq!(window.find("sidebar-privacy").label(), Some("隐藏金额"));
        window.click("sidebar-privacy", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(preferences.read(cx).amounts_hidden()));
}

#[gpui_kit::test]
fn the_record_editor_has_the_same_privacy_switch_in_its_account_sidebar(cx: &mut TestAppContext) {
    let (handle, _) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        window.render_frame(cx);
        assert!(window.try_find("snapshot-editor").is_some());
        assert!(window.try_find("navigation-collapse").is_none());
        assert_eq!(window.find("sidebar-privacy").label(), Some("显示金额"));
        window.click("sidebar-privacy", cx);
    })
    .unwrap();
    assert!(!hidden(cx));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("sidebar-privacy").label(), Some("隐藏金额"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn display_settings_offer_all_appearance_modes(cx: &mut TestAppContext) {
    let (handle, _shell) = open_shell(cx);
    let preferences = cx.update(|cx| Preferences::global(cx));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(workbench::shortcut!(","), cx);
    })
    .unwrap();

    for (id, expected) in [
        ("appearance-light", Appearance::Light),
        ("appearance-dark", Appearance::Dark),
        ("appearance-system", Appearance::System),
    ] {
        cx.update_window(handle, |_, window, cx| window.click(id, cx))
            .unwrap();
        cx.update(|cx| assert_eq!(preferences.read(cx).appearance(), expected));
    }
}

fn source(cx: &mut TestAppContext) -> DataSource {
    cx.update(|cx| LedgerModel::global(cx).read(cx).source())
}

#[gpui_kit::test]
fn an_empty_ledger_offers_import_and_demo_and_demo_can_be_left(cx: &mut TestAppContext) {
    let (handle, _shell) = open_shell(cx);
    assert_eq!(source(cx), DataSource::Empty);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("import").visible());
        window.click("demo", cx);
    })
    .unwrap();
    assert_eq!(source(cx), DataSource::Demo);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("import").is_none());
        window.click("exit-demo", cx);
    })
    .unwrap();
    assert_eq!(source(cx), DataSource::Empty);
}

#[gpui_kit::test]
fn demo_data_is_never_written_to_the_local_store(cx: &mut TestAppContext) {
    let storage = Storage::in_memory(None);
    let (handle, _shell) = open_shell_with(cx, storage.clone());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("demo", cx);
    })
    .unwrap();

    let saved = storage.with(|store| store.load_ledger().unwrap()).unwrap();
    assert!(saved.is_empty());
    cx.update(|cx| assert!(!LedgerModel::global(cx).read(cx).has_saved_ledger()));
}

#[gpui_kit::test]
fn importing_a_backup_saves_it_and_replaces_the_demo(cx: &mut TestAppContext) {
    let storage = Storage::in_memory(None);
    let (handle, shell) = open_shell_with(cx, storage.clone());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("demo", cx);
        let json = full_backup(&demo_ledger());
        shell.update(cx, |shell, cx| {
            shell.import_text("备份.json", json, window, cx)
        });
        assert!(
            !window.has_active_dialog(cx),
            "nothing to confirm on an empty ledger"
        );
    })
    .unwrap();

    assert_eq!(source(cx), DataSource::Saved);
    let persisted = storage.with(|store| store.load_ledger().unwrap()).unwrap();
    assert_eq!(persisted, demo_ledger());
}

#[gpui_kit::test]
fn replacing_an_existing_ledger_asks_first(cx: &mut TestAppContext) {
    let mut seeded = Store::open_in_memory().unwrap();
    seeded.replace_ledger(&demo_ledger()).unwrap();
    let storage = Storage::from_store(seeded, None);
    let (handle, shell) = open_shell_with(cx, storage);
    assert_eq!(source(cx), DataSource::Saved);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| {
            shell.import_text("备份.json", full_backup(&demo_ledger()), window, cx)
        });
        assert!(window.has_active_dialog(cx), "replacing must be confirmed");
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_invalid_backup_is_reported_and_changes_nothing(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| {
            shell.import_text("坏.json", "{\"账户\": 1}".to_owned(), window, cx)
        });
        assert!(window.has_active_dialog(cx), "the problems should be shown");
    })
    .unwrap();
    assert_eq!(source(cx), DataSource::Empty);
}

#[gpui_kit::test]
fn importing_is_refused_when_the_local_database_is_unavailable(cx: &mut TestAppContext) {
    open_shell_with(cx, Storage::unavailable("磁盘只读"));
    let result = cx.update(|cx| {
        LedgerModel::global(cx).update(cx, |model, cx| {
            model.import(&full_backup(&demo_ledger()), cx)
        })
    });
    assert!(matches!(result, Err(ImportError::Storage(reason)) if reason.contains("磁盘只读")));
    assert_eq!(source(cx), DataSource::Empty);
}

#[gpui_kit::test]
fn clearing_removes_the_saved_ledger_and_tools(cx: &mut TestAppContext) {
    let mut seeded = Store::open_in_memory().unwrap();
    seeded.replace_ledger(&demo_ledger()).unwrap();
    let storage = Storage::from_store(seeded, None);
    let (handle, shell) = open_shell_with(cx, storage.clone());
    let tools = tools_model(cx);
    let today = chrono::Local::now().date_naive();
    cx.update(|cx| {
        tools.update(cx, |model, cx| {
            for subscription in demo_subscriptions(today) {
                model.add_liability(subscription, cx).unwrap();
            }
        })
    });

    show(cx, &shell, Destination::Settings);
    click(cx, handle, "settings-clear");
    cx.update_window(handle, |_, window, cx| window.click("ok", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(source(cx), DataSource::Empty);
    assert!(cx.update(|cx| tools.read(cx).data().is_empty()));
    assert!(
        !storage
            .with(|store| store.has_tool_items().unwrap())
            .unwrap()
    );
    // 只剩工具数据时也能清空。
    cx.update(|cx| {
        tools.update(cx, |model, cx| {
            let subscription = demo_subscriptions(today).remove(0);
            model.add_liability(subscription, cx).unwrap();
        })
    });
    assert!(cx.update(|cx| LedgerModel::global(cx).read(cx).has_saved_data()));
    let result = cx.update(|cx| LedgerModel::global(cx).update(cx, |model, cx| model.clear(cx)));
    assert!(result.is_ok());
    assert!(
        !storage
            .with(|store| store.has_tool_items().unwrap())
            .unwrap()
    );
    assert!(
        storage
            .with(|store| store.load_ledger().unwrap())
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
fn appearance_is_remembered_but_privacy_always_starts_on(cx: &mut TestAppContext) {
    let storage = Storage::in_memory(None);
    let (handle, _shell) = open_shell_with(cx, storage.clone());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(workbench::shortcut!(","), cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.click("appearance-light", cx);
        window.press(workbench::shortcut!("shift-h"), cx);
    })
    .unwrap();
    assert_eq!(
        storage
            .with(|store| store.setting("appearance").unwrap())
            .unwrap()
            .as_deref(),
        Some("light")
    );
    cx.update(|cx| assert!(!Preferences::global(cx).read(cx).amounts_hidden()));

    // 重新启动：同一个数据库。
    let mut restarted = TestAppContext::single();
    open_shell_with(&mut restarted, storage);
    restarted.update(|cx| {
        let preferences = Preferences::global(cx).read(cx);
        assert_eq!(preferences.appearance(), Appearance::Light);
        assert!(preferences.amounts_hidden());
    });
}

fn market_status(cx: &mut TestAppContext) -> MarketStatus {
    cx.update(|cx| MarketService::global(cx).read(cx).status().clone())
}

fn flat_prices(calls: Arc<AtomicUsize>) -> Arc<dyn Fetcher> {
    Arc::new(Flat {
        closes: HashMap::from([
            ("USDCNY=X", "7"),
            ("HKDCNY=X", "0.9"),
            ("SGDCNY=X", "5"),
            ("GC=F", "3110.34768"),
            ("BTC-USD", "50000"),
            ("ETH-USD", "3000"),
            ("SOL-USD", "150"),
            ("USDT-USD", "1"),
            ("QQQ", "600"),
            ("GLDM", "70"),
            ("NVDA", "140"),
            ("BRK-B", "500"),
            ("0700.HK", "350"),
            ("D05.SI", "40"),
            ("^GSPC", "5000"),
        ]),
        calls,
    })
}

fn net_worth(cx: &mut TestAppContext) -> Decimal {
    cx.update(|cx| {
        let ledger = LedgerModel::global(cx).read(cx).ledger().clone();
        let book = MarketService::global(cx).read(cx).book().clone();
        valuation::value_snapshot(
            ledger.latest().unwrap(),
            &book,
            ledger::Fiat::Cny,
            valuation::Basis::SnapshotDate,
        )
        .net_worth()
    })
}

#[gpui_kit::test]
fn an_empty_ledger_asks_the_market_for_nothing(cx: &mut TestAppContext) {
    let calls = Arc::new(AtomicUsize::new(0));
    open_shell_with_market(cx, Storage::in_memory(None), flat_prices(calls.clone()));
    cx.run_until_parked();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(market_status(cx), MarketStatus::Idle);
}

#[gpui_kit::test]
fn the_demo_ledger_is_valued_from_fetched_prices_and_the_cache_is_filled(cx: &mut TestAppContext) {
    let calls = Arc::new(AtomicUsize::new(0));
    let storage = Storage::in_memory(None);
    let (handle, _shell) = open_shell_with_market(cx, storage.clone(), flat_prices(calls.clone()));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("demo", cx);
    })
    .unwrap();
    assert_eq!(market_status(cx), MarketStatus::Refreshing);
    cx.run_until_parked();

    assert!(matches!(market_status(cx), MarketStatus::Updated { failed, .. } if failed.is_empty()));
    assert!(calls.load(Ordering::SeqCst) >= 10);
    let cached = storage
        .with(|store| store.price_coverage().unwrap())
        .unwrap();
    assert!(cached.contains_key("USDCNY=X") && cached.contains_key("GC=F"));
    assert!(net_worth(cx) > Decimal::ZERO);
}

#[gpui_kit::test]
fn without_a_network_the_ledger_is_still_valued_and_gaps_are_reported(cx: &mut TestAppContext) {
    let (handle, _shell) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("demo", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let MarketStatus::Updated {
        failed, offline, ..
    } = market_status(cx)
    else {
        panic!("expected a finished refresh");
    };
    assert!(offline);
    assert!(!failed.is_empty(), "every request failed");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let refresh = window.find("refresh-market");
        let label = refresh.label().unwrap();
        assert!(label.contains("离线"));
        assert!(failed.iter().all(|code| label.contains(code)));
    })
    .unwrap();

    // 估值照常给出结果：人民币余额算进去，缺行情的被标出而不是猜一个数。
    let (missing, cost_based, total) = cx.update(|cx| {
        let ledger = LedgerModel::global(cx).read(cx).ledger().clone();
        let book = MarketService::global(cx).read(cx).book().clone();
        let valuation = valuation::value_snapshot(
            ledger.latest().unwrap(),
            &book,
            ledger::Fiat::Cny,
            valuation::Basis::SnapshotDate,
        );
        (
            valuation.missing(),
            valuation.cost_based(),
            valuation.net_worth(),
        )
    });
    assert!(missing > 0);
    assert_eq!(
        cost_based, 0,
        "cost fallback needs the cost currency's rate"
    );
    assert!(total > Decimal::ZERO);
}

#[gpui_kit::test]
fn cached_prices_serve_a_restart_without_any_request(cx: &mut TestAppContext) {
    let mut seeded = store::Store::open_in_memory().unwrap();
    seeded.replace_ledger(&demo_ledger()).unwrap();
    let storage = Storage::from_store(seeded, None);

    let calls = Arc::new(AtomicUsize::new(0));
    open_shell_with_market(cx, storage.clone(), flat_prices(calls.clone()));
    cx.run_until_parked();
    let first_run = calls.load(Ordering::SeqCst);
    assert!(first_run > 0);
    let valued = net_worth(cx);

    // 同一个数据库，再启动一次，而且这次没有网络。
    let mut restarted = TestAppContext::single();
    open_shell_with_market(&mut restarted, storage, Arc::new(Offline));
    restarted.run_until_parked();
    assert_eq!(
        market_status(&mut restarted),
        MarketStatus::UpToDate,
        "nothing needed fetching"
    );
    assert_eq!(net_worth(&mut restarted), valued);
}

#[gpui_kit::test]
fn the_refresh_shortcut_and_status_button_force_new_requests(cx: &mut TestAppContext) {
    let mut seeded = store::Store::open_in_memory().unwrap();
    seeded.replace_ledger(&demo_ledger()).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let (handle, _shell) = open_shell_with_market(
        cx,
        Storage::from_store(seeded, None),
        flat_prices(calls.clone()),
    );
    cx.run_until_parked();
    let before = calls.load(Ordering::SeqCst);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(workbench::shortcut!("r"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let after_shortcut = calls.load(Ordering::SeqCst);
    assert!(after_shortcut > before);

    cx.update_window(handle, |_, window, cx| window.click("refresh-market", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(calls.load(Ordering::SeqCst) > after_shortcut);
}

fn open_demo(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<Shell>) {
    let mut seeded = store::Store::open_in_memory().unwrap();
    seeded.replace_ledger(&demo_ledger()).unwrap();
    let opened = open_shell_with_market(
        cx,
        Storage::from_store(seeded, None),
        flat_prices(Arc::new(AtomicUsize::new(0))),
    );
    cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn the_overview_shows_net_worth_and_a_trend_range_control(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("net-worth").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn scrubbing_the_overview_updates_the_balance_and_respects_privacy(cx: &mut TestAppContext) {
    let (handle, _) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("net-worth").label(), Some("••••••"));
        window.click("sidebar-privacy", cx);
    })
    .unwrap();
    let current = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let label = window.find("net-worth").label().unwrap().to_owned();
            window.hover("overview-scrub", cx);
            label
        })
        .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_ne!(window.find("net-worth").label(), Some(current.as_str()));
        window.hover("sidebar-privacy", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("net-worth").label(), Some(current.as_str()));
        window.click("sidebar-privacy", cx);
        window.hover("overview-scrub", cx);
        window.render_frame(cx);
        assert_eq!(window.find("net-worth").label(), Some("••••••"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn asset_filters_hide_small_rows_and_only_one_detail_can_be_open(cx: &mut TestAppContext) {
    use ledger::{Account, AccountKind, Fiat, Holding, Ledger, Position, Region, Snapshot};
    let accounts = ["甲钱包", "乙钱包", "微额"]
        .map(|name| Account::new(name, AccountKind::Bank, Region::Domestic));
    let record = Snapshot::new(
        "2026-12-05".parse().unwrap(),
        vec![
            Position::new("甲钱包", Holding::fiat(Fiat::Cny, "50".parse().unwrap())),
            Position::new("乙钱包", Holding::fiat(Fiat::Cny, "1".parse().unwrap())),
            Position::new("微额", Holding::fiat(Fiat::Cny, "0.99".parse().unwrap())),
        ],
    );
    let ledger = Ledger::new(accounts.into(), vec![record]).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.replace_ledger(&ledger).unwrap();
    let (handle, _) = open_shell_with(cx, Storage::from_store(store, None));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        window.render_frame(cx);
        window.click("asset-filter-cash", cx);
        window.click("asset-hide-small", cx);
        window.render_frame(cx);
        assert!(window.try_find("asset-row-微额:fiat:CNY:1").is_none());
        assert!(window.try_find("asset-row-乙钱包:fiat:CNY:1").is_some());
        window.click("asset-row-甲钱包:fiat:CNY:1", cx);
        window.render_frame(cx);
        assert!(window.try_find("asset-detail-甲钱包:fiat:CNY:1").is_some());
        assert_eq!(window.find("asset-detail-value").label(), Some("••••••"));
        window.click("asset-row-乙钱包:fiat:CNY:1", cx);
        window.render_frame(cx);
        assert!(window.try_find("asset-detail-甲钱包:fiat:CNY:1").is_none());
        assert!(window.try_find("asset-detail-乙钱包:fiat:CNY:1").is_some());
        assert_eq!(window.find("asset-detail-value").label(), Some("••••••"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn assets_switch_grouping_search_and_show_the_selected_account(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        assert!(window.try_find("asset-group-stock").is_some());
        window.click("asset-by-account", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("asset-account-示例证券").is_some());
        window.press(workbench::shortcut!("f"), cx);
        window.input("示例证券", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("asset-account-示例证券", cx);
    })
    .unwrap();
    cx.update(|cx| assert_eq!(shell.read(cx).selected_account(), Some("示例证券")));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("asset-detail-value").label(), Some("••••••"));
        window.press(workbench::shortcut!("f"), cx);
        window.press(workbench::shortcut!("a"), cx);
        window.input("usdt", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("asset-account-示例交易所").is_some());
        assert!(window.try_find("asset-account-示例储蓄").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn asset_shares_use_total_assets_even_when_the_ledger_has_debt(cx: &mut TestAppContext) {
    let (handle, _) = open_demo(cx);
    let share = |amount: Decimal, total: Decimal| {
        format!(
            "{:.2}%",
            (amount / total * Decimal::ONE_HUNDRED).round_dp(2)
        )
    };
    let (stock_share, liability_share) = cx.update(|cx| {
        let model = LedgerModel::global(cx);
        let snapshot = model.read(cx).ledger().latest().unwrap();
        let market = MarketService::global(cx);
        let valued = valuation::value_snapshot(
            snapshot,
            market.read(cx).book(),
            ledger::Fiat::Cny,
            valuation::Basis::Latest,
        );
        assert_ne!(valued.assets(), valued.net_worth());
        let groups = valuation::class_totals(snapshot, &valued);
        (
            share(groups[&valuation::AssetClass::Stock], valued.assets()),
            share(-valued.liabilities(), valued.assets()),
        )
    });
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .within("asset-group-stock")
                .find("asset-share")
                .label(),
            Some(stock_share.as_str())
        );
        assert_eq!(
            window
                .within("asset-group-liability")
                .find("asset-share")
                .label(),
            Some(liability_share.as_str())
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn movers_open_the_matching_public_quote_in_privacy_mode(cx: &mut TestAppContext) {
    let (handle, _) = open_demo(cx);
    assert!(hidden(cx));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let name = window
            .find("summary-mover-0700.HK")
            .label()
            .unwrap()
            .to_owned();
        assert_eq!(name, "0700.HK");
        window.click("summary-mover-0700.HK", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("quote-price").label(), Some("HK$350.00"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn crypto_mover_and_quotes_share_the_local_open(cx: &mut TestAppContext) {
    let (handle, _) = open_demo(cx);
    cx.update(|cx| {
        let market = MarketService::global(cx).read(cx);
        assert_eq!(
            market.book().change_percent("BTC-USD"),
            Some(Decimal::from(25))
        );
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("summary-mover-BTC", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-change").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn assets_offer_import_without_a_ledger(cx: &mut TestAppContext) {
    let (handle, _shell) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        window.render_frame(cx);
        assert!(window.try_find("assets-card-total").is_none());
        assert!(window.try_find("empty-import").is_some());
    })
    .unwrap();
}

fn latest_date(cx: &mut TestAppContext) -> chrono::NaiveDate {
    cx.update(|cx| {
        LedgerModel::global(cx)
            .read(cx)
            .ledger()
            .latest()
            .unwrap()
            .date()
    })
}

fn snapshot_count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| LedgerModel::global(cx).read(cx).ledger().snapshots().len())
}

fn latest_value_of_first_account(cx: &mut TestAppContext) -> rust_decimal::Decimal {
    cx.update(|cx| {
        let model = LedgerModel::global(cx).read(cx);
        let latest = model.ledger().latest().unwrap();
        let holding = latest.holdings_of("示例储蓄").next().unwrap().clone();
        ledger::primary_amount(&holding)
    })
}

#[gpui_kit::test]
fn new_snapshot_opens_an_editor_that_starts_clean_and_cancels_without_asking(
    cx: &mut TestAppContext,
) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        window.render_frame(cx);
        assert!(window.try_find("snapshot-editor").is_some());
        assert!(window.try_find("editor-account-示例储蓄").is_some());
        assert!(window.try_find("field-0-0").is_some());

        window.click("editor-cancel", cx);
        assert!(
            !window.has_active_dialog(cx),
            "an untouched draft needs no confirmation"
        );
        window.render_frame(cx);
        assert!(window.try_find("snapshot-editor").is_none());
    })
    .unwrap();
    assert!(!cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn editing_a_value_and_saving_updates_the_ledger(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let date = latest_date(cx);
    let before = latest_value_of_first_account(cx);
    let count = snapshot_count(cx);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| shell.open_editor(Some(date), window, cx));
        window.render_frame(cx);
        window.click("field-0-0", cx);
        window.input("7", cx);
    })
    .unwrap();
    // 输入框的变化在这一轮结束后才送达订阅者，所以分开两步。
    assert!(cx.update(|cx| shell.read(cx).has_unsaved_snapshot()));
    cx.update_window(handle, |_, window, cx| window.click("editor-save", cx))
        .unwrap();

    assert_eq!(snapshot_count(cx), count, "editing replaces the snapshot");
    assert_ne!(latest_value_of_first_account(cx), before);
    assert!(
        !cx.update(|cx| shell.read(cx).is_editing()),
        "the editor closes after saving"
    );
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn the_titlebar_close_button_checks_for_an_unsaved_record(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("window-minimize").label(), Some("最小化窗口"));
        assert_eq!(window.find("window-zoom").label(), Some("进入全屏"));
        window.click("nav-new-snapshot", cx);
        shell.update(cx, |shell, _| {
            shell.set_draft_date("2099-01-01".parse().unwrap())
        });
    })
    .unwrap();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("window-close", cx);
        window.render_frame(cx);
        assert!(window.try_find_by_label("放弃修改").is_some());
        window.press("escape", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(shell.read(cx).has_unsaved_snapshot()));
}

#[gpui_kit::test]
fn a_change_that_is_not_saved_is_confirmed_before_it_is_dropped(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let date = latest_date(cx);
    let before = latest_value_of_first_account(cx);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| shell.open_editor(Some(date), window, cx));
        window.render_frame(cx);
        window.click("field-0-0", cx);
        window.input("7", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.click("editor-cancel", cx);
        assert!(window.has_active_dialog(cx), "discarding must be confirmed");
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
    assert_eq!(latest_value_of_first_account(cx), before);

    // 带着改动去别的页面也要问。
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("1"), cx);
    })
    .unwrap();
    assert_eq!(
        cx.update(|cx| shell.read(cx).destination()),
        Destination::Records
    );
}

#[gpui_kit::test]
fn a_value_that_is_not_a_number_blocks_saving_and_is_reported(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let date = latest_date(cx);
    let before = latest_value_of_first_account(cx);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| shell.open_editor(Some(date), window, cx));
        window.render_frame(cx);
        window.click("field-0-0", cx);
        window.press(workbench::shortcut!("a"), cx);
        window.input("abc", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| window.click("editor-save", cx))
        .unwrap();
    assert!(
        cx.update(|cx| shell.read(cx).is_editing()),
        "saving is refused"
    );
    assert_eq!(latest_value_of_first_account(cx), before);
}

#[gpui_kit::test]
fn a_new_snapshot_on_a_taken_date_lists_the_problem_and_can_jump_to_it(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let date = latest_date(cx);
    let count = snapshot_count(cx);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| {
            shell.open_editor(None, window, cx);
            shell.set_draft_date(date);
        });
        window.render_frame(cx);
        window.click("editor-save", cx);
        window.render_frame(cx);
        assert!(window.try_find("editor-issues").is_some());
    })
    .unwrap();
    assert_eq!(snapshot_count(cx), count);
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn demo_data_can_be_edited_but_not_saved(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("demo", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        window.render_frame(cx);
        assert!(window.try_find("snapshot-editor").is_some());
        window.click("editor-save", cx);
    })
    .unwrap();
    assert!(
        cx.update(|cx| shell.read(cx).is_editing()),
        "the disabled save does nothing"
    );
}

#[gpui_kit::test]
fn deleting_a_snapshot_asks_first_and_then_removes_it(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    let count = snapshot_count(cx);
    let first = cx.update(|cx| {
        LedgerModel::global(cx)
            .read(cx)
            .ledger()
            .latest()
            .unwrap()
            .date()
    });

    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("5"), cx);
        window.render_frame(cx);
        assert!(window.try_find("snapshot-list").is_some());
        window.click(
            gpui_kit::SharedString::from(format!("record-menu-{first}")),
            cx,
        );
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
    })
    .unwrap();
    assert_eq!(snapshot_count(cx), count);
    cx.update_window(handle, |_, window, cx| window.click("ok", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(snapshot_count(cx), count - 1);
}

#[gpui_kit::test]
fn an_empty_ledger_can_start_its_first_manual_record(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("5"), cx);
        window.click("record-empty-new", cx);
        assert!(window.try_find("editor-new-account").is_some());
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn double_click_opens_record_focus_mode(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let date = latest_date(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("5"), cx);
        window.double_click(gpui_kit::SharedString::from(format!("record-{date}")), cx);
        assert!(window.try_find("snapshot-editor").is_some());
        assert!(window.try_find("snapshot-list").is_none());
        assert!(window.try_find("editor-ai").is_some());
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn a_new_account_can_be_added_in_the_editor(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| shell.open_editor(None, window, cx));
        window.render_frame(cx);
        window.click("editor-new-account", cx);
        window.render_frame(cx);
        // 新账户在对话框里填，不在账户列表里展开。
        assert!(window.has_active_dialog(cx));
        window.click("new-account-name", cx);
        window.input("新钱包", cx);
        window.click("new-account-save", cx);
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert!(window.try_find("editor-account-新钱包").is_some());
        // 新账户还没有持仓：表格里给出说明。
        assert!(window.try_find("editor-no-holdings").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_editor_lists_one_amount_per_holding_and_edits_the_rest_in_a_drawer(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.simulate_window_resize(handle, size(px(1200.), px(2400.)));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("n"), cx);
        window.render_frame(cx);
        assert!(window.try_find("editor-holdings").is_some());
        // 表格里每行只有数量一个输入框，其余字段不展开。
        assert!(window.try_find("row-0").is_some());
        assert!(window.try_find("holding-form").is_none());
    })
    .unwrap();
    let draft_amount =
        |cx: &mut TestAppContext| cx.update(|cx| shell.read(cx).has_unsaved_snapshot());

    // 点名称打开详情抽屉；取消后什么都不变。
    click(cx, handle, "row-open-0");
    assert!(exists(cx, handle, "holding-form"));
    click(cx, handle, "holding-cancel");
    assert!(!exists(cx, handle, "holding-form"));
    assert!(!draft_amount(cx));

    // 在银行账户里加一笔定期：选种类后在抽屉里填，点「添加」才进表格。
    let bank = cx.update(|cx| {
        let ledger = workbench::LedgerModel::global(cx).read(cx).ledger().clone();
        ledger
            .accounts()
            .iter()
            .find(|account| account.kind() == ledger::AccountKind::Bank)
            .unwrap()
            .name()
            .to_owned()
    });
    cx.update_window(handle, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            shell.select_editor_account(&bank, window, cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
    let rows_before = cx.update_window(handle, |_, window, _| {
        (0..50)
            .take_while(|index| {
                window
                    .try_find(gpui_kit::SharedString::from(format!("row-{index}")))
                    .is_some()
            })
            .count()
    });
    let rows_before = rows_before.unwrap();
    // 银行账户能加法币、定期、基金：第二项是定期。
    pick(cx, handle, "add-holding", 1);
    assert!(exists(cx, handle, "holding-form"));
    type_into(cx, handle, "holding-name", "三年期");
    type_into(cx, handle, "holding-principal", "50000");
    type_into(cx, handle, "holding-apr", "2.5");
    // 填了年化就算出到期收益。
    assert!(exists(cx, handle, "holding-preview"));
    click(cx, handle, "holding-save");
    assert!(!exists(cx, handle, "holding-form"));
    assert!(exists(cx, handle, leak(format!("row-{rows_before}"))));
    assert!(draft_amount(cx));
}

#[gpui_kit::test]
fn asset_groups_collapse_and_keep_selection_with_the_keyboard(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    // 演示持仓多，窗口拉高，让股票分组整个露出来。
    cx.simulate_window_resize(handle, size(px(1200.), px(2400.)));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        window.render_frame(cx);
        window.click("asset-group-stock", cx);
        window.press("left", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("asset-row-示例证券:stock:QQQ:1").is_none());
        window.press("right", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("asset-row-示例证券:stock:QQQ:1").is_some());
        window.press("down", cx);
        window.press("enter", cx);
        assert!(window.try_find("asset-open-quote").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn gold_scenario_is_collapsed_until_opened(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        window.click("asset-filter-gold", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("asset-row-实物金:bar:金条:1", cx);
        window.press(workbench::shortcut!("shift-h"), cx);
        assert!(window.try_find("gold-scenario-price").is_none());
        window.click("gold-scenario", cx);
        window.click("gold-scenario-price", cx);
        window.input("4000", cx);
        assert!(window.try_find("asset-detail-value").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_trends_page_shows_the_net_worth_chart_and_can_switch_to_candles(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("4"), cx);
        window.render_frame(cx);
        assert!(window.try_find("analysis").is_some());
        assert!(window.try_find("trends-area").is_some());
        assert!(window.try_find("trends-candles").is_none());
        assert!(window.try_find("breakdown").is_some());
        assert!(window.try_find("review").is_none());
        window.click("chart-candles", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("trends-candles").is_some());
        assert!(window.try_find("trends-area").is_none());
        window.click("trends-return", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("trends-return-chart").is_some());
        assert!(window.try_find("trends-candles").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_distribution_and_milestones_tabs_render_and_milestones_hide_in_privacy_mode(
    cx: &mut TestAppContext,
) {
    let (handle, _) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("4"), cx);
        window.click("analysis-allocation", cx);
        window.render_frame(cx);
        assert!(window.try_find("distribution-pie").is_some());
        window.click("dimension-region", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("distribution-pie").is_some());
        window.click("analysis-review", cx);
        window.render_frame(cx);
        assert!(window.try_find("milestones").is_none());
        assert!(window.try_find("review").is_some());
        window.press(workbench::shortcut!("shift-h"), cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("milestones").is_some());
        window.press(workbench::shortcut!("shift-h"), cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("milestones").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_snapshot_can_be_recorded_from_the_keyboard_alone(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let count = snapshot_count(cx);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(workbench::shortcut!("n"), cx);
        window.render_frame(cx);
        assert!(window.try_find("snapshot-editor").is_some());
        // 光标已经在第一个输入框里，直接改数。
        window.input("5", cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).has_unsaved_snapshot()));

    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("down"), cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("s"), cx);
    })
    .unwrap();

    assert_eq!(snapshot_count(cx), count + 1);
    assert!(!cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn the_command_palette_opens_and_jumps_to_an_account(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(workbench::shortcut!("k"), cx);
        assert!(window.has_active_dialog(cx), "the palette is a dialog");
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.input("示例证券", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        assert!(
            !window.has_active_dialog(cx),
            "confirming closes the palette"
        );
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(shell.read(cx).destination(), Destination::Assets);
        assert_eq!(shell.read(cx).selected_account(), Some("示例证券"));
    });
}

#[gpui_kit::test]
fn settings_change_preferences_immediately(cx: &mut TestAppContext) {
    let (handle, _shell) = open_shell(cx);
    let preferences = cx.update(|cx| Preferences::global(cx));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!(","), cx);
        window.render_frame(cx);
        assert!(window.try_find("settings").is_some());
        window.click("rise-green-up", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(
            preferences.read(cx).rise_color(),
            workbench::RiseColor::GreenUp
        )
    });

    pick(cx, handle, "setting-currency", 1);
    cx.update(|cx| assert_eq!(preferences.read(cx).currency().code(), "USD"));

    cx.update_window(handle, |_, window, cx| {
        window.click("setting-backup-reminder", cx)
    })
    .unwrap();
    cx.update(|cx| assert!(!preferences.read(cx).backup_reminder()));
    // 这台机器没有验证能力，所以不提供这个选项。
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("setting-require-auth").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn settings_cards_fill_the_page_width(cx: &mut TestAppContext) {
    let (handle, _) = open_shell(cx);
    for width in [1200., 1800.] {
        cx.simulate_window_resize(handle, size(px(width), px(780.)));
        cx.update_window(handle, |_, window, cx| {
            window.press(workbench::shortcut!(","), cx);
            window.render_frame(cx);
            let slot = window.find("page").bounds();
            let settings = window.find("settings").bounds();
            // 宽窗口里整页仍居中、最宽 1200。
            assert!(settings.size.width <= px(1200.));
            assert_eq!(
                settings.left() - slot.left(),
                slot.right() - settings.right()
            );
            // 卡片铺满内容区（左右各留 24 的内边距）。
            for index in 0..4usize {
                let card = window.find(("settings-section", index)).bounds();
                assert_eq!(card.size.width, settings.size.width - px(48.));
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn settings_has_no_sub_items_in_the_navigation(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let settings = window.find_by_label("设置");
        assert_eq!(settings.expanded(), None, "not an expandable branch");
        for label in ["显示", "隐私", "数据", "关于"] {
            assert!(
                window
                    .within("navigation")
                    .try_find_by_label(label)
                    .is_none(),
                "{label} is not in the navigation"
            );
        }
        window.press(workbench::shortcut!(","), cx);
        window.render_frame(cx);
        assert!(window.try_find(("settings-section", 2usize)).is_some());
    })
    .unwrap();
    cx.update(|cx| assert_eq!(shell.read(cx).destination(), Destination::Settings));
}

struct FakeAuth(bool);

impl workbench::Authenticator for FakeAuth {
    fn available(&self) -> bool {
        true
    }

    fn verify(&self, _: &str) -> bool {
        self.0
    }
}

fn hidden(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| Preferences::global(cx).read(cx).amounts_hidden())
}

#[gpui_kit::test]
fn showing_amounts_asks_for_verification_when_it_is_required(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    cx.update(|cx| {
        workbench::set_authenticator(cx, Arc::new(FakeAuth(false)));
        Preferences::global(cx)
            .update(cx, |preferences, cx| preferences.set_require_auth(true, cx));
    });

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("sidebar-privacy", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(hidden(cx), "a failed verification keeps the amounts hidden");

    cx.update(|cx| workbench::set_authenticator(cx, Arc::new(FakeAuth(true))));
    cx.update_window(handle, |_, window, cx| window.click("sidebar-privacy", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!hidden(cx));

    // 隐藏不需要验证。
    cx.update_window(handle, |_, window, cx| window.click("sidebar-privacy", cx))
        .unwrap();
    assert!(hidden(cx));
}

#[gpui_kit::test]
fn a_saved_ledger_that_was_never_exported_gets_a_backup_reminder(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("attention-process", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("attention-backup").is_some());
        window.press("escape", cx);
    })
    .unwrap();

    let preferences = cx.update(|cx| Preferences::global(cx));
    cx.update(|cx| preferences.update(cx, |p, cx| p.set_backup_reminder(false, cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("attention-backup").is_none());
    })
    .unwrap();
}

fn tools_model(cx: &mut TestAppContext) -> gpui_kit::Entity<workbench::ToolsModel> {
    cx.update(|cx| workbench::ToolsModel::global(cx))
}

fn type_into(
    cx: &mut TestAppContext,
    handle: gpui_kit::AnyWindowHandle,
    id: &'static str,
    text: &'static str,
) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
        window.input(text, cx);
    })
    .unwrap();
}

fn click(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, id: &'static str) {
    // 抽屉有滑入动画，等它到位再点。
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// 在下拉框 `id` 里选第 `index` 项（从 0 起）：点开后用方向键移到那一项再回车。
fn pick(
    cx: &mut TestAppContext,
    handle: gpui_kit::AnyWindowHandle,
    id: &'static str,
    index: usize,
) {
    click(cx, handle, id);
    cx.update_window(handle, |_, window, cx| {
        for _ in 0..=index {
            window.press("down", cx);
        }
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn exists(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn show(cx: &mut TestAppContext, shell: &Entity<Shell>, destination: Destination) {
    cx.update(|cx| shell.update(cx, |shell, cx| shell.show(destination, cx)));
}

#[gpui_kit::test]
fn commands_6_to_9_open_the_first_four_tools_listed_in_the_sidebar(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    for (key, destination, nav) in [
        (
            workbench::shortcut!("6"),
            Destination::Savings,
            "nav-savings",
        ),
        (workbench::shortcut!("7"), Destination::Items, "nav-items"),
        (
            workbench::shortcut!("8"),
            Destination::Liabilities,
            "nav-liabilities",
        ),
        (workbench::shortcut!("9"), Destination::Gifts, "nav-gifts"),
    ] {
        cx.update_window(handle, |_, window, cx| {
            window.press(key, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert_eq!(cx.update(|cx| shell.read(cx).destination()), destination);
        assert!(exists(cx, handle, nav));
    }
    assert!(!exists(cx, handle, "nav-tools"));
}

#[gpui_kit::test]
fn a_savings_plan_is_added_through_the_drawer_and_shows_a_card(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    show(cx, &shell, Destination::Savings);
    click(cx, handle, "savings-empty-add");
    assert!(exists(cx, handle, "plan-form"));
    type_into(cx, handle, "plan-name", "旅行");
    type_into(cx, handle, "plan-amount", "3000");
    click(cx, handle, "plan-save");
    let model = tools_model(cx);
    let id = cx.update(|cx| {
        let plans = model.read(cx).data().plans.clone();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].value.name, "旅行");
        plans[0].id
    });
    assert!(!exists(cx, handle, "plan-form"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(gpui_kit::SharedString::from(format!("plan-card-{id}")))
                .is_some()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn invalid_tool_input_keeps_the_drawer_open_with_a_message(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    show(cx, &shell, Destination::Savings);
    click(cx, handle, "savings-empty-add");
    click(cx, handle, "plan-save");
    assert!(exists(cx, handle, "plan-form"));
    assert!(exists(cx, handle, "plan-error"));
    let model = tools_model(cx);
    assert!(cx.update(|cx| model.read(cx).data().plans.is_empty()));
}

#[gpui_kit::test]
fn an_item_is_added_expanded_one_at_a_time_and_deleted(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    show(cx, &shell, Destination::Items);
    assert!(exists(cx, handle, "items-empty"));
    click(cx, handle, "items-empty-add");
    type_into(cx, handle, "item-name", "键盘");
    type_into(cx, handle, "item-price", "300");
    click(cx, handle, "item-save");
    let model = tools_model(cx);
    // 再加一件，验证同一时间只展开一行。
    cx.update(|cx| {
        model.update(cx, |model, cx| {
            let mut item = model.data().items[0].value.clone();
            item.name = "鼠标".to_owned();
            model.add_item(item, cx).unwrap();
        })
    });
    let ids: Vec<i64> = cx.update(|cx| model.read(cx).data().items.iter().map(|i| i.id).collect());
    assert_eq!(ids.len(), 2);
    for id in &ids {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(gpui_kit::SharedString::from(format!("item-row-{id}")), cx);
            window.render_frame(cx);
        })
        .unwrap();
    }
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(gpui_kit::SharedString::from(format!(
                    "item-detail-{}",
                    ids[0]
                )))
                .is_none()
        );
        assert!(
            window
                .try_find(gpui_kit::SharedString::from(format!(
                    "item-detail-{}",
                    ids[1]
                )))
                .is_some()
        );
    })
    .unwrap();
    cx.update(|cx| model.update(cx, |model, cx| model.delete_item(ids[0], cx).unwrap()));
    assert_eq!(cx.update(|cx| model.read(cx).data().items.len()), 1);
}

#[gpui_kit::test]
fn a_subscription_is_added_as_a_recurring_payment(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    show(cx, &shell, Destination::Liabilities);
    assert!(exists(cx, handle, "liabilities-empty"));
    click(cx, handle, "liability-new");
    // 菜单第二项：定期支出。
    cx.update_window(handle, |_, window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .unwrap();
    // 默认是订阅，平台可选；押金只在房租时出现。
    assert!(exists(cx, handle, "recurring-platform"));
    assert!(!exists(cx, handle, "recurring-deposit"));
    type_into(cx, handle, "recurring-name", "音乐");
    type_into(cx, handle, "recurring-amount", "30");
    click(cx, handle, "recurring-save");
    assert!(exists(cx, handle, "liabilities-recurring"));
    let model = tools_model(cx);
    let saved = cx.update(|cx| model.read(cx).data().liabilities[0].value.clone());
    let tools::Liability::Recurring(recurring) = saved else {
        panic!("a recurring payment")
    };
    assert_eq!(recurring.category, tools::Category::Subscription);
    assert_eq!(recurring.platform, Some(tools::Platform::AppStore));
    assert!(recurring.auto_pay);

    // 不再续：到本期最后一天为止，之后在「已结束」里。
    let id = cx.update(|cx| model.read(cx).data().liabilities[0].id);
    let today = chrono::Local::now().date_naive();
    cx.update(|cx| {
        model.update(cx, |model, cx| {
            model
                .edit_liability(
                    id,
                    |liability| {
                        if let tools::Liability::Recurring(r) = liability {
                            r.stop(today);
                        }
                        Ok(())
                    },
                    cx,
                )
                .unwrap()
        })
    });
    let ended = cx.update(|cx| match &model.read(cx).data().liabilities[0].value {
        tools::Liability::Recurring(r) => r.end,
        _ => None,
    });
    assert!(ended.is_some_and(|end| end >= today));
}

#[gpui_kit::test]
fn a_gift_creates_its_person_and_the_next_one_can_follow(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    show(cx, &shell, Destination::Gifts);
    // 空白时中间只有说明，没有按钮；左上角的按钮直接打开表单。
    assert!(exists(cx, handle, "gifts-empty"));
    assert!(!exists(cx, handle, "gifts-empty-add"));
    click(cx, handle, "gift-new");
    type_into(cx, handle, "gift-contact", "张三");
    // 新人员：要选关系，并提示保存时建档。
    assert!(exists(cx, handle, "gift-relation"));
    assert!(exists(cx, handle, "gift-preview"));
    // 事项类型必填，没有预设。
    type_into(cx, handle, "gift-amount", "800");
    click(cx, handle, "gift-save");
    assert!(exists(cx, handle, "gift-error"));
    type_into(cx, handle, "gift-occasion", "婚礼");
    // 币种是下拉框。
    pick(cx, handle, "gift-currency", 1);
    click(cx, handle, "gift-again");
    let model = tools_model(cx);
    let (contacts, gifts) = cx.update(|cx| {
        let data = model.read(cx).data();
        (data.contacts.clone(), data.gifts.clone())
    });
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].value.name, "张三");
    assert_eq!(gifts.len(), 1);
    assert_eq!(gifts[0].value.contact, contacts[0].id);
    assert_eq!(gifts[0].value.direction, tools::Direction::Given);
    assert_eq!(gifts[0].value.occasion, "婚礼");
    assert_eq!(gifts[0].value.present.currency(), ledger::Fiat::Usd);

    // 「再记一笔」打开了新表单：点建议里的人员，不再要求选关系。
    assert!(exists(cx, handle, "gift-form"));
    click(cx, handle, "gift-contact-pick-0");
    assert!(!exists(cx, handle, "gift-relation"));
    type_into(cx, handle, "gift-amount", "200");
    click(cx, handle, "gift-save");
    let (contacts, gifts) = cx.update(|cx| {
        let data = model.read(cx).data();
        (data.contacts.len(), data.gifts.clone())
    });
    assert_eq!(contacts, 1);
    assert_eq!(gifts.len(), 2);
    assert_eq!(gifts[1].value.contact, gifts[0].value.contact);
    // 「再记一笔」沿用了事项类型。
    assert_eq!(gifts[1].value.occasion, "婚礼");
    assert!(exists(cx, handle, "gifts-summary"));
    assert!(exists(cx, handle, "gifts-people"));
}

/// 把演示数据里的礼金写进本机，返回 `(演示 id, 新 id)`：先人员，后往来。
fn seed_gifts(cx: &mut TestAppContext, before: Option<tools::Contact>) -> Vec<(i64, i64)> {
    let tools = tools_model(cx);
    let today = chrono::Local::now().date_naive();
    let demo = tools::demo::collection(today, &[]);
    cx.update(|cx| {
        tools.update(cx, |model, cx| {
            if let Some(contact) = before {
                model.add_contact(contact, cx).unwrap();
            }
            let mut ids = Vec::new();
            for stored in &demo.contacts {
                ids.push((
                    stored.id,
                    model.add_contact(stored.value.clone(), cx).unwrap(),
                ));
            }
            let contacts: std::collections::HashMap<i64, i64> = ids.iter().copied().collect();
            for stored in &demo.gifts {
                let mut gift = stored.value.clone();
                gift.contact = contacts[&gift.contact];
                ids.push((stored.id, model.add_gift(gift, cx).unwrap()));
            }
            ids
        })
    })
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

#[gpui_kit::test]
fn the_gifts_page_shows_people_events_and_records(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    let ids: std::collections::HashMap<i64, i64> = seed_gifts(cx, None).into_iter().collect();
    show(cx, &shell, Destination::Gifts);
    assert!(exists(cx, handle, "gifts-summary"));
    assert!(exists(cx, handle, "gifts-people"));
    let cousin = ids[&60];
    click(cx, handle, leak(format!("gift-contact-row-{cousin}")));
    assert!(exists(
        cx,
        handle,
        leak(format!("gift-contact-detail-{cousin}"))
    ));
    click(cx, handle, "gifts-tab-events");
    assert!(exists(cx, handle, "gifts-events"));
    click(cx, handle, "gift-event-row-0");
    assert!(exists(cx, handle, "gift-event-detail-0"));
    click(cx, handle, "gifts-tab-records");
    assert!(exists(cx, handle, "gifts-records"));
    click(cx, handle, "gifts-only-received");
    // 演示里 70 是收到的礼，81 是送出的礼。
    assert!(exists(cx, handle, leak(format!("gift-{}", ids[&70]))));
    assert!(!exists(cx, handle, leak(format!("gift-{}", ids[&81]))));
}

#[gpui_kit::test]
fn gifts_and_their_people_survive_a_backup(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    let tools = tools_model(cx);
    // 先建一个没有往来的人，让下标和 id 错开。
    seed_gifts(
        cx,
        Some(tools::Contact {
            name: "没有往来".into(),
            relation: tools::Relation::Other,
            note: None,
        }),
    );
    let names = |cx: &mut TestAppContext| -> Vec<(String, String)> {
        cx.update(|cx| {
            let data = tools.read(cx).data();
            data.gifts
                .iter()
                .map(|gift| {
                    (
                        data.contact(gift.value.contact).unwrap().name.clone(),
                        gift.value.occasion.clone(),
                    )
                })
                .collect()
        })
    };
    let before = names(cx);
    let json = cx.update(|cx| shell.read(cx).backup_json(cx)).unwrap();
    let (_, staged) = Store::stage_full_json(&json).unwrap();
    assert_eq!(staged.tool_items("contacts").unwrap().len(), 7);
    assert_eq!(staged.tool_items("gifts").unwrap().len(), 12);
    // 换成别的数据，再导入备份恢复。
    let first = cx.update(|cx| tools.read(cx).data().contacts[0].id);
    cx.update(|cx| tools.update(cx, |model, cx| model.delete_contact(first, cx).unwrap()));
    cx.update_window(handle, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.run_import("测试", &json, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| tools.read(cx).data().contacts.len()), 7);
    assert_eq!(names(cx), before);
}

#[gpui_kit::test]
fn the_liabilities_page_totals_what_is_owed(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    cx.update(|cx| {
        let today = chrono::Local::now().date_naive();
        let collection = tools::demo::collection(today, &[]);
        let model = tools_model_in(cx);
        // 信用卡在前；定期支出引用的卡换成新 id。
        let mut ids = HashMap::new();
        for stored in collection.liabilities {
            let mut value = stored.value;
            if let tools::Liability::Recurring(r) = &mut value {
                r.card = r.card.map(|card| ids[&card]);
            }
            let id = model.update(cx, |model, cx| model.add_liability(value, cx).unwrap());
            ids.insert(stored.id, id);
        }
    });
    show(cx, &shell, Destination::Liabilities);
    assert!(exists(cx, handle, "liabilities-summary"));
    assert!(exists(cx, handle, "liabilities-calendar"));
    assert!(exists(cx, handle, "liabilities-cards"));
}

#[gpui_kit::test]
fn the_cash_flow_page_projects_balances_and_opens_each_source(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let model = tools_model(cx);
    cx.update(|cx| {
        let today = chrono::Local::now().date_naive();
        let mut sub = demo_subscriptions(today).remove(0);
        // 自动扣款当天就算已付，从明天开始才进现金流。
        if let tools::Liability::Recurring(r) = &mut sub {
            r.first = today + chrono::Duration::days(1);
            r.resume();
        }
        model.update(cx, |model, cx| model.add_liability(sub, cx).unwrap());
    });
    click(cx, handle, "nav-cash-flow");
    assert_eq!(
        cx.update(|cx| shell.read(cx).destination()),
        Destination::CashFlow
    );
    assert!(exists(cx, handle, "cash-flow-summary"));
    assert!(exists(cx, handle, "cash-flow-list"));
    // 金额隐藏时不画余额曲线。
    assert!(!exists(cx, handle, "cash-flow-balance-plot"));
    click(cx, handle, "sidebar-privacy");
    assert!(exists(cx, handle, "cash-flow-balance-plot"));

    click(cx, handle, "cash-flow-30");
    assert!(exists(cx, handle, "cash-flow-row-0"));
    click(cx, handle, "cash-flow-sources-button");
    assert!(exists(cx, handle, "cash-flow-sources-content"));
    click(cx, handle, "cash-flow-terms");

    click(cx, handle, "cash-flow-row-0");
    assert_ne!(
        cx.update(|cx| shell.read(cx).destination()),
        Destination::CashFlow
    );
}

#[gpui_kit::test]
fn the_cash_flow_page_works_without_snapshots_or_liabilities(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    show(cx, &shell, Destination::Liabilities);
    assert!(exists(cx, handle, "liabilities-empty"));
    assert!(!exists(cx, handle, "cash-flow-list"));
    show(cx, &shell, Destination::CashFlow);
    assert!(exists(cx, handle, "cash-flow-no-snapshot"));
    assert!(exists(cx, handle, "cash-flow-empty"));
}

fn tools_model_in(cx: &mut gpui_kit::App) -> gpui_kit::Entity<workbench::ToolsModel> {
    workbench::ToolsModel::global(cx)
}

#[gpui_kit::test]
fn a_due_subscription_raises_a_notice_that_opens_its_row(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    let tools = tools_model(cx);
    let today = chrono::Local::now().date_naive();
    cx.update(|cx| {
        tools.update(cx, |model, cx| {
            let mut subscription = demo_subscriptions(today).remove(0);
            if let tools::Liability::Recurring(r) = &mut subscription {
                r.first = today + chrono::Duration::days(2);
            }
            model.add_liability(subscription, cx).unwrap();
        })
    });
    cx.run_until_parked();
    let notices = cx.update(|cx| workbench::NoticesModel::global(cx));
    let (key, count) = cx.update(|cx| {
        let model = notices.read(cx);
        (model.notices()[0].key.clone(), model.count(today))
    });
    assert_eq!(count, 1);
    click(cx, handle, "notifications");
    assert!(exists(cx, handle, "notifications-list"));
    cx.update_window(handle, |_, window, cx| {
        window.click(gpui_kit::SharedString::from(format!("notice-{key}")), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| shell.read(cx).destination()),
        Destination::Liabilities
    );
    // 通知不会因为来源被删除而消失，只是变灰。
    let id = cx.update(|cx| tools.read(cx).data().liabilities[0].id);
    cx.update(|cx| tools.update(cx, |model, cx| model.delete_liability(id, cx).unwrap()));
    cx.run_until_parked();
    cx.update(|cx| {
        let model = notices.read(cx);
        assert_eq!(model.notices().len(), 1);
        assert!(model.notices()[0].orphaned);
        assert_eq!(model.count(today), 0);
    });
}

#[gpui_kit::test]
fn backups_carry_tools_and_importing_replaces_them(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    let tools = tools_model(cx);
    let today = chrono::Local::now().date_naive();
    cx.update(|cx| {
        tools.update(cx, |model, cx| {
            for subscription in demo_subscriptions(today) {
                model.add_liability(subscription, cx).unwrap();
            }
        })
    });
    let exported = cx.update(|cx| shell.read(cx).backup_json(cx)).unwrap();
    let (_, staged) = Store::stage_full_json(&exported).unwrap();
    assert_eq!(staged.tool_items("liabilities").unwrap().len(), 11);

    // 导入一份没有工具数据的备份：工具数据被整体替换。
    let json = full_backup(&demo_ledger());
    cx.update_window(handle, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.run_import("测试", &json, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| tools.read(cx).data().liabilities.is_empty()));
}

#[gpui_kit::test]
fn analysis_exposes_review_sort_and_the_allocation_sections(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("4"), cx);
        window.click("analysis-review", cx);
        window.click("review-sort-volatility", cx);
        assert!(window.try_find("review").is_some());
        window.click("analysis-allocation", cx);
        window.render_frame(cx);
        for id in [
            "allocation-current",
            "allocation-rows",
            "allocation-history",
            "concentration",
        ] {
            assert!(window.try_find(id).is_some(), "{id}");
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn allocation_switches_between_class_and_region_in_privacy_mode(cx: &mut TestAppContext) {
    let (handle, _shell) = open_demo(cx);
    assert!(hidden(cx));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("4"), cx);
        window.click("analysis-allocation", cx);
        window.click("dimension-region", cx);
        window.render_frame(cx);
        assert!(window.try_find("allocation-rows").is_some());
        window.click("dimension-class", cx);
        window.render_frame(cx);
        assert!(window.try_find("allocation-history").is_some());
        window.click("allocation-map", cx);
        window.render_frame(cx);
        assert!(window.try_find("landscape").is_some());
        window.click("dimension-class", cx);
        window.render_frame(cx);
        // 点开有多个持仓的账户，改铺它的持仓；返回后回到账户层。
        let mut opened = false;
        for account in [
            "示例储蓄",
            "示例证券",
            "示例交易所",
            "示例港卡",
            "示例公积金",
        ] {
            let id = gpui_kit::SharedString::from(format!("map-tile-{account}"));
            if window.try_find(id.clone()).is_none() {
                continue;
            }
            window.click(id, cx);
            window.render_frame(cx);
            if window.try_find("map-back").is_some() {
                opened = true;
                break;
            }
        }
        assert!(opened);
        assert!(window.try_find("landscape").is_some());
        window.click("map-back", cx);
        window.render_frame(cx);
        assert!(window.try_find("map-back").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_poster_leaves_out_amounts_while_they_are_hidden(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(hidden(cx));
    let poster = cx
        .update(|cx| shell.update(cx, |shell, cx| shell.build_poster(cx)))
        .unwrap();
    assert!(poster.amounts.is_none());
    assert!(poster.series.len() >= 2);
    assert!(poster.rise_color.starts_with('#') && poster.rise_color.len() == 7);

    cx.update(|cx| Preferences::global(cx).update(cx, |p, cx| p.set_amounts_hidden(false, cx)));
    let shown = cx
        .update(|cx| shell.update(cx, |shell, cx| shell.build_poster(cx)))
        .unwrap();
    assert!(shown.amounts.is_some());
}

#[gpui_kit::test]
fn a_ledger_with_one_snapshot_cannot_make_a_poster(cx: &mut TestAppContext) {
    let (_handle, shell) = open_shell(cx);
    assert!(
        cx.update(|cx| shell.update(cx, |shell, cx| shell.build_poster(cx)))
            .is_err()
    );
}

#[gpui_kit::test]
fn manual_entry_can_be_started_from_the_sidebar(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.click("nav-new-snapshot", cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn an_ai_reply_is_imported_into_the_editor_for_review(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let account = cx.update(|cx| shell.read(cx).first_account_name(cx));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        window.render_frame(cx);
        window.click("editor-ai", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("ai-import").is_some());
        let bad = "好的\n{\"positions\":[{\"account\":\"不存在\",\"holding\":{\"kind\":\"fiat\",\"currency\":\"CNY\",\"amount\":\"1\"}}]}";
        shell.update(cx, |shell, cx| shell.set_ai_reply(bad, window, cx));
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| window.click("ai-import-run", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("ai-problems").is_some(),
            "a bad reply is explained in the dialog"
        );
    })
    .unwrap();
    // 失败的回复不改动编辑器里的草稿。
    assert!(cx.update(|cx| shell.read(cx).is_editing()));

    let good = format!(
        "{{\"notes\":[\"测试说明\"],\"unresolved\":[\"某基金\"],\"positions\":[{{\"account\":\"{account}\",\"unchanged\":true}}]}}"
    );
    cx.update_window(handle, |_, window, cx| {
        window.press("escape", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx), "escape closes the dialog");
        window.click("editor-ai", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| shell.set_ai_reply(&good, window, cx));
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| window.click("ai-import-run", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("snapshot-editor").is_some());
        assert!(window.try_find("import-banner").is_some());
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn the_prompt_includes_the_users_text_and_known_accounts(cx: &mut TestAppContext) {
    let (_handle, shell) = open_demo(cx);
    let prompt = cx.update(|cx| shell.read(cx).ai_prompt(cx));
    assert!(prompt.contains("【原文】"));
    let account = cx.update(|cx| shell.read(cx).first_account_name(cx));
    assert!(prompt.contains(&account));
}

#[gpui_kit::test]
fn the_editor_shows_progress_and_what_was_dropped_since_last_time(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    // 演示持仓多，窗口拉高，让编辑器底部「已删除」一栏也露出来。
    cx.simulate_window_resize(handle, size(px(1200.), px(2400.)));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("n"), cx);
        window.render_frame(cx);
        assert!(window.try_find("editor-progress").is_some());
        assert!(
            window.try_find("editor-removed").is_none(),
            "nothing dropped yet"
        );
    })
    .unwrap();
    // 行尾菜单的第二项是「移除」。
    pick(cx, handle, "row-menu-0", 1);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("editor-removed").is_some(),
            "the dropped holding is listed"
        );
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).has_unsaved_snapshot()));
    cx.update_window(handle, |_, window, cx| {
        window.click("undo-holding-示例储蓄:fiat:CNY:1", cx);
        window.render_frame(cx);
        assert!(window.try_find("editor-removed").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_quotes_page_shows_price_change_chart_and_stats_for_a_stock(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("3"), cx);
        window.render_frame(cx);
        assert!(window.try_find("quotes").is_some());
        assert!(window.try_find("quote-stock").is_some());
        assert!(window.try_find("quote-price").is_some());
        assert!(window.try_find("quote-change").is_some());
        assert!(window.try_find("quote-stats").is_some());
        assert!(window.try_find("quote-holding").is_some());
        assert!(window.try_find("quote-followed").is_none());
        assert!(window.try_find("quote-search-results").is_none());
        assert!(window.try_find("quote-unfollow").is_none());
    })
    .unwrap();
    // 切到 K 线，再换一只股票。
    cx.update_window(handle, |_, window, cx| window.click("quote-candles", cx))
        .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-candle-chart").is_some());
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| window.click("quote-QQQ", cx))
        .unwrap();
    cx.update(|cx| assert_eq!(shell.read(cx).selected_quote(), Some("QQQ")));
    cx.update_window(handle, |_, window, cx| window.click("span-1y", cx))
        .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-stock").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_quote_search_finds_yahoo_symbols_to_follow_below_the_holdings(cx: &mut TestAppContext) {
    let storage = Storage::in_memory(None);
    let calls = Arc::new(AtomicUsize::new(0));
    let (handle, shell) = open_shell_with_market(
        cx,
        storage.clone(),
        Arc::new(Flat {
            closes: HashMap::from([("CNY=X", "7.1234"), ("CNYHKD=X", "1.09")]),
            calls: calls.clone(),
        }),
    );
    // 边输入边搜，停一会儿才发请求。
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("3"), cx);
        window.click("quote-search", cx);
        window.input("cny", cx);
        window.render_frame(cx);
        assert!(window.try_find("quote-search-results").is_some());
        assert!(window.try_find("quote-result-CNY=X").is_none());
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-result-CNYHKD=X").is_some());
        window.click("quote-result-CNY=X", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(shell.read(cx).selected_quote(), Some("CNY=X")));
    assert_eq!(
        storage
            .with(|store| store.setting("followed_quotes").unwrap())
            .flatten()
            .as_deref(),
        Some("CNY=X\tUSD/CNY")
    );
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        // 关注后清空搜索，关注的行情列在分割线下。
        assert!(window.try_find("quote-search-results").is_none());
        assert!(window.try_find("quote-followed").is_some());
        assert!(window.try_find("quote-CNY=X").is_some());
        assert!(window.try_find("quote-stock").is_some());
        assert_eq!(window.find("quote-price").label(), Some("7.1234 X"));
        assert!(window.try_find("quote-holding").is_none());
        window.press(workbench::shortcut!("r"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // 已关注的不再出现在搜索结果里；回车关注第一条。
    cx.update_window(handle, |_, window, cx| {
        window.click("quote-search", cx);
        window.input("cny", cx);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-result-CNY=X").is_none());
        assert!(window.try_find("quote-result-CNYHKD=X").is_some());
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(shell.read(cx).selected_quote(), Some("CNY=X")));
    cx.update_window(handle, |_, window, cx| {
        window.click("quote-unfollow", cx);
        window.render_frame(cx);
        assert!(window.try_find("quote-CNY=X").is_none());
        assert!(window.try_find("quote-followed").is_none());
    })
    .unwrap();
    assert_eq!(
        storage
            .with(|store| store.setting("followed_quotes").unwrap())
            .flatten()
            .as_deref(),
        Some("")
    );
}

#[gpui_kit::test]
fn a_stock_in_assets_opens_and_returns_from_quotes(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("2"), cx);
        window.click("asset-filter-stock", cx);
        window.render_frame(cx);
        window.click("asset-row-示例证券:stock:QQQ:1", cx);
        window.click("asset-open-quote", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(shell.read(cx).destination(), Destination::Quotes);
        assert_eq!(shell.read(cx).selected_quote(), Some("QQQ"));
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("quote-to-holdings", cx);
        assert!(
            window
                .try_find("asset-detail-示例证券:stock:QQQ:1")
                .is_some()
        );
    })
    .unwrap();
    cx.update(|cx| assert_eq!(shell.read(cx).destination(), Destination::Assets));
}

#[gpui_kit::test]
fn a_fund_in_quotes_shows_its_recorded_nav_history(cx: &mut TestAppContext) {
    use ledger::{
        Account, AccountKind, Fiat, FundPosition, Holding, Ledger, Position, Region, Snapshot,
    };
    let fund = |nav: &str, date: &str| {
        Holding::Fund(
            FundPosition::new(
                "110011",
                "示例基金",
                "1000".parse().unwrap(),
                nav.parse().unwrap(),
            )
            .with_nav_date(date.parse().unwrap()),
        )
    };
    let ledger = Ledger::new(
        vec![Account::new(
            "招商银行",
            AccountKind::Bank,
            Region::Domestic,
        )],
        vec![
            Snapshot::new(
                "2026-10-28".parse().unwrap(),
                vec![
                    Position::new("招商银行", Holding::fiat(Fiat::Cny, "1".parse().unwrap())),
                    Position::new("招商银行", fund("2.5", "2026-10-27")),
                ],
            ),
            Snapshot::new(
                "2026-12-05".parse().unwrap(),
                vec![
                    Position::new("招商银行", Holding::fiat(Fiat::Cny, "1".parse().unwrap())),
                    Position::new("招商银行", fund("2.8", "2026-12-04")),
                ],
            ),
        ],
    )
    .unwrap();
    let mut seeded = store::Store::open_in_memory().unwrap();
    seeded.replace_ledger(&ledger).unwrap();
    let (handle, _shell) = open_shell_with_market(
        cx,
        Storage::from_store(seeded, None),
        flat_prices(Arc::new(AtomicUsize::new(0))),
    );
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("3"), cx);
        window.render_frame(cx);
        assert!(window.try_find("quote-fund").is_some());
        assert!(window.try_find("quote-fund-chart").is_some());
        assert!(window.try_find("quote-fund-holding").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn crypto_and_gold_appear_in_quotes_with_their_own_price_series(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("3"), cx);
        window.render_frame(cx);
        assert!(
            window.try_find("quote-BTC").is_some(),
            "held crypto is listed"
        );
        assert!(
            window.try_find("quote-GOLD").is_some(),
            "held gold is listed"
        );
    })
    .unwrap();
    for code in ["BTC", "GOLD"] {
        cx.update(|cx| shell.update(cx, |shell, cx| shell.quotes_select_for_test(code, cx)));
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("quote-stock").is_some(), "{code}");
            assert!(window.try_find("quote-price").is_some(), "{code}");
            assert!(window.try_find("quote-holding").is_some(), "{code}");
        })
        .unwrap();
    }
}

struct IntradayFixture {
    requests: Arc<AtomicUsize>,
}

impl Fetcher for IntradayFixture {
    fn fetch(&self, need: &Need) -> Result<Series, FetchError> {
        Flat {
            closes: HashMap::from([("BTC-USD", "50000")]),
            calls: Arc::new(AtomicUsize::new(0)),
        }
        .fetch(need)
    }

    fn fetch_intraday(
        &self,
        symbol: &str,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<market::IntradayBar>, FetchError> {
        assert_eq!(symbol, "BTC-USD");
        assert!(end > start);
        if self.requests.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(FetchError::Network("首次请求模拟离线".to_owned()));
        }
        Ok([40000, 48000, 50000]
            .into_iter()
            .enumerate()
            .map(|(index, close)| market::IntradayBar {
                time: start + chrono::Duration::minutes(index as i64 * 5),
                open: Decimal::from(close - 100),
                high: Decimal::from(close + 100),
                low: Decimal::from(close - 200),
                close: Decimal::from(close),
            })
            .collect())
    }
}

#[gpui_kit::test]
fn intraday_requests_only_on_the_crypto_day_view_and_retries_after_a_failure(
    cx: &mut TestAppContext,
) {
    let requests = Arc::new(AtomicUsize::new(0));
    let (handle, shell) = open_shell_with_market(
        cx,
        Storage::in_memory(None),
        Arc::new(IntradayFixture {
            requests: requests.clone(),
        }),
    );
    cx.update(|cx| LedgerModel::global(cx).update(cx, |model, cx| model.start_demo(cx)));
    cx.run_until_parked();
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("3"), cx);
        window.render_frame(cx);
        assert!(window.try_find("span-1d").is_none());
        shell.update(cx, |shell, cx| {
            shell.show_quote("BTC".to_owned(), window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("span-1d").is_some());
        assert!(window.try_find("quote-candles").is_none());
        assert!(window.try_find("quote-intraday-retry").is_some());
        window.click("quote-intraday-retry", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-intraday-chart").is_some());
        assert!(window.try_find("quote-intraday-retry").is_none());
        window.press(workbench::shortcut!("r"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(requests.load(Ordering::SeqCst), 3);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("span-1m", cx);
        window.render_frame(cx);
        assert!(window.try_find("quote-intraday-chart").is_none());
        assert!(window.try_find("quote-candles").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn ai_fill_asks_before_replacing_a_hand_edited_draft(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        window.render_frame(cx);
        shell.update(cx, |shell, _| {
            shell.set_draft_date("2026-12-31".parse().unwrap())
        });
        window.render_frame(cx);
        window.click("editor-ai", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx), "asks first");
        assert!(
            window.try_find("ai-import").is_none(),
            "waits before opening AI"
        );
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).has_unsaved_snapshot()));
}

#[gpui_kit::test]
fn an_info_button_opens_its_explanation_on_click(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);
    // 「关于」在设置页最下面，窗口拉高才看得到。
    cx.simulate_window_resize(handle, size(px(1200.), px(1100.)));
    show(cx, &shell, Destination::Settings);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(!exists(cx, handle, "about-info-content"));
    click(cx, handle, "about-info");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    assert!(exists(cx, handle, "about-info-content"));
}

#[gpui_kit::test]
fn the_statement_covers_every_part_of_the_demo_ledger(cx: &mut TestAppContext) {
    let (_handle, shell) = open_shell(cx);
    cx.update(|cx| shell.update(cx, |shell, cx| shell.start_demo(cx)));
    cx.run_until_parked();
    let statement = cx
        .update(|cx| shell.update(cx, |shell, cx| shell.build_statement(cx)))
        .unwrap();
    let titles: Vec<&str> = statement
        .sections
        .iter()
        .map(|s| s.title.as_str())
        .collect();
    for expected in [
        "摘要",
        "净资产走势",
        "资产配置",
        "账户",
        "攒钱计划",
        "物品",
        "定期支出",
        "负债",
        "礼金",
        "近期事项",
        "说明",
    ] {
        assert!(titles.contains(&expected), "missing {expected}: {titles:?}");
    }
    assert!(titles.iter().any(|t| t.starts_with("持仓明细")));
    let Ok(fonts) = statement::Fonts::system() else {
        return;
    };
    let bytes = statement::pdf(&statement, &fonts).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    if let Ok(path) = std::env::var("STATEMENT_SAMPLE") {
        std::fs::write(path, bytes).unwrap();
    }
}

#[gpui_kit::test]
fn an_empty_ledger_has_no_statement(cx: &mut TestAppContext) {
    let (_handle, shell) = open_shell(cx);
    let result = cx.update(|cx| shell.update(cx, |shell, cx| shell.build_statement(cx)));
    assert!(result.is_err());
}

#[gpui_kit::test]
fn statement_preview_scrolls_in_the_workspace_and_saves_only_on_request(cx: &mut TestAppContext) {
    let (handle, shell) = open_shell(cx);

    click(cx, handle, "nav-statement");
    assert!(exists(cx, handle, "statement-preview-document"));
    cx.update_window(handle, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert_eq!(window.find("page").label(), Some("结单"));
    })
    .unwrap();
    assert!(!cx.did_prompt_for_new_path());

    // The PDF renderer requires an installed Chinese font.
    if statement::Fonts::system().is_err() {
        return;
    }
    click(cx, handle, "nav-overview");
    cx.update(|cx| shell.update(cx, |shell, cx| shell.start_demo(cx)));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("k"), cx);
        assert!(window.has_active_dialog(cx));
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| window.input("预览结单", cx))
        .unwrap();
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, point};
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert!(
            window
                .try_find(("statement-preview-page", 0usize))
                .is_some()
        );
        let position = window.find("statement-preview-document").bounds().center();
        window.simulate_mouse_move(position, cx);
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-900.))),
                modifiers: Default::default(),
                touch_phase: TouchPhase::Moved,
                source: Default::default(),
            }),
            cx,
        );
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(("statement-preview-page", 0usize))
                .is_none()
        );
        assert!(
            window
                .try_find(("statement-preview-page", 1usize))
                .is_some()
        );
        assert!(window.try_find("statement-next-page").is_none());
    })
    .unwrap();
    assert!(!cx.did_prompt_for_new_path());

    click(cx, handle, "statement-save-pdf");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert!(exists(cx, handle, "statement-preview-document"));

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("statement.pdf");
    click(cx, handle, "statement-save-pdf");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    assert!(std::fs::read(path).unwrap().starts_with(b"%PDF"));
    click(cx, handle, "nav-overview");
    assert!(!exists(cx, handle, "statement-preview-document"));
}

#[gpui_kit::test]
fn crypto_cost_can_be_set_and_cleared_in_the_snapshot_editor(cx: &mut TestAppContext) {
    let date = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    let amount = Decimal::new(5, 1);
    let original = ledger::Ledger::new(
        vec![ledger::Account::new(
            "交易所",
            ledger::AccountKind::Exchange,
            ledger::Region::Overseas,
        )],
        vec![ledger::Snapshot::new(
            date,
            vec![ledger::Position::new(
                "交易所",
                ledger::Holding::crypto(ledger::Crypto::Btc, amount),
            )],
        )],
    )
    .unwrap();
    let storage = Storage::in_memory(None);
    storage.with(|store| store.replace_ledger(&original).unwrap());
    let (handle, shell) = open_shell_with(cx, storage.clone());
    let edit = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            shell.update(cx, |shell, cx| shell.open_editor(Some(date), window, cx));
        })
        .unwrap();
    };
    let saved_cost = || {
        storage
            .with(|store| {
                let ledger = store.load_ledger().unwrap();
                let ledger::Holding::Crypto(coin) =
                    ledger.latest().unwrap().positions()[0].holding()
                else {
                    panic!("expected crypto");
                };
                assert_eq!(coin.amount(), amount);
                (coin.unit_cost(), coin.total_cost(), coin.cost_currency())
            })
            .unwrap()
    };

    edit(cx);
    click(cx, handle, "row-open-0");
    type_into(cx, handle, "holding-unit_cost", "60000");
    pick(cx, handle, "holding-cost_currency", 2);
    click(cx, handle, "holding-save");
    click(cx, handle, "editor-save");
    assert_eq!(
        saved_cost(),
        (
            Some(Decimal::new(60000, 0)),
            Some(Decimal::new(30000, 0)),
            Some(ledger::Fiat::Hkd)
        )
    );

    edit(cx);
    click(cx, handle, "row-open-0");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("holding-unit_cost", cx);
        window.press(workbench::shortcut!("a"), cx);
        window.press("backspace", cx);
    })
    .unwrap();
    click(cx, handle, "holding-save");
    assert!(cx.update(|cx| shell.read(cx).has_unsaved_snapshot()));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("s"), cx);
    })
    .unwrap();
    assert!(!cx.update(|cx| shell.read(cx).is_editing()));
    assert_eq!(saved_cost(), (None, None, None));
}

#[gpui_kit::test]
fn importing_keeps_a_copy_even_when_only_tool_data_exists(cx: &mut TestAppContext) {
    let backups = tempfile::tempdir().unwrap();
    let seeded = Store::open_in_memory().unwrap();
    seeded.save_tool_item("items", None, "{}").unwrap();
    let storage = Storage::from_store(seeded, Some(backups.path().to_owned()));
    open_shell_with(cx, storage.clone());

    cx.update(|cx| {
        LedgerModel::global(cx).update(cx, |model, cx| {
            model.import(&full_backup(&demo_ledger()), cx)
        })
    })
    .unwrap();
    assert_eq!(std::fs::read_dir(backups.path()).unwrap().count(), 1);
    // 备份里的工具数据（空）连同账本一起写入。
    assert!(
        !storage
            .with(|store| store.has_tool_items().unwrap())
            .unwrap()
    );
}

#[gpui_kit::test]
fn an_old_format_backup_is_refused_and_changes_nothing(cx: &mut TestAppContext) {
    let seeded = Store::open_in_memory().unwrap();
    seeded.save_tool_item("items", None, "{}").unwrap();
    let storage = Storage::from_store(seeded, None);
    open_shell_with(cx, storage.clone());

    rust_i18n::set_locale("zh-CN");
    let old =
        r#"{"format": "yian-backup", "version": 3, "accounts": [], "snapshots": [], "tools": {}}"#;
    let result =
        cx.update(|cx| LedgerModel::global(cx).update(cx, |model, cx| model.import(old, cx)));
    assert!(
        matches!(&result, Err(ImportError::Invalid(reason)) if reason.contains("旧版本")),
        "{result:?}"
    );
    let older_schema = full_backup(&demo_ledger()).replacen(
        &format!("\"schema_version\": {}", store::LATEST_VERSION),
        "\"schema_version\": 9",
        1,
    );
    let result = cx.update(|cx| {
        LedgerModel::global(cx).update(cx, |model, cx| model.import(&older_schema, cx))
    });
    assert!(matches!(result, Err(ImportError::Invalid(_))), "{result:?}");
    assert_eq!(source(cx), DataSource::Empty);
    assert!(
        storage
            .with(|store| store.has_tool_items().unwrap())
            .unwrap()
    );
}

#[gpui_kit::test]
fn quitting_with_an_unsaved_record_asks_first(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        shell.update(cx, |shell, _| {
            shell.set_draft_date("2099-01-01".parse().unwrap())
        });
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-q"
            } else {
                "ctrl-q"
            },
            cx,
        );
        window.render_frame(cx);
        assert!(window.try_find_by_label("放弃修改").is_some());
        window.press("escape", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(shell.read(cx).has_unsaved_snapshot()));
}

#[gpui_kit::test]
fn a_record_dated_in_the_future_is_not_saved(cx: &mut TestAppContext) {
    let (handle, shell) = open_demo(cx);
    let count = snapshot_count(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-new-snapshot", cx);
        shell.update(cx, |shell, _| {
            shell.set_draft_date("2099-01-01".parse().unwrap())
        });
        shell.update(cx, |shell, cx| shell.save_editor(window, cx));
    })
    .unwrap();
    assert_eq!(snapshot_count(cx), count);
    assert!(cx.update(|cx| shell.read(cx).is_editing()));
}

#[gpui_kit::test]
fn the_trend_tab_has_a_profit_calendar_with_month_and_year_views(cx: &mut TestAppContext) {
    use chrono::Datelike as _;

    let today = chrono::Local::now().date_naive();
    let demo = demo_ledger();
    let first = &demo.snapshots()[0];
    let earlier =
        chrono::NaiveDate::from_ymd_opt(first.date().year().min(today.year()) - 1, 12, 1).unwrap();
    let mut snapshots = demo.snapshots().to_vec();
    snapshots.push(ledger::Snapshot::new(earlier, first.positions().to_vec()));
    let ledger = ledger::Ledger::new(demo.accounts().to_vec(), snapshots).unwrap();
    let mut seeded = Store::open_in_memory().unwrap();
    seeded.replace_ledger(&ledger).unwrap();
    let (handle, _) = open_shell_with_market(
        cx,
        Storage::from_store(seeded, None),
        flat_prices(Arc::new(AtomicUsize::new(0))),
    );
    cx.run_until_parked();
    let january = format!("calendar-month-{}-01", today.year());
    let february = format!("calendar-month-{}-02", today.year());
    let earlier_cell = format!("calendar-month-{}", earlier.format("%Y-%m"));
    // 日历在走势页最下面，窗口拉高才能直接点到。
    cx.simulate_window_resize(handle, size(px(1600.), px(2600.)));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("4"), cx);
        window.render_frame(cx);
        assert!(window.try_find("profit-calendar").is_some());
        assert!(window.try_find("calendar-title").is_some());
        assert!(window.try_find("calendar-next").is_some());
        assert!(window.try_find("calendar-month-grid").is_some());
        window.click("calendar-previous", cx);
        window.click("calendar-year", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("calendar-year-grid").is_some());
        assert!(window.try_find("calendar-month-grid").is_none());
        assert!(window.try_find("calendar-previous").is_none());
        assert!(window.try_find("calendar-next").is_none());
        let january = window.find(january).bounds();
        let february = window.find(february).bounds();
        assert_eq!(january.top(), february.top());
        assert!(january.right() < february.left());
        assert!(january.bottom() < window.find(earlier_cell.clone()).bounds().top());
        window.click(earlier_cell, cx);
        window.render_frame(cx);
        assert!(window.try_find("calendar-month-grid").is_some());
        assert!(window.try_find("calendar-next").is_some());
        assert!(window.try_find("calendar-year-grid").is_none());
    })
    .unwrap();
}

fn demo_store() -> Storage {
    let mut seeded = Store::open_in_memory().unwrap();
    seeded.replace_ledger(&demo_ledger()).unwrap();
    Storage::from_store(seeded, None)
}

#[gpui_kit::test]
fn the_return_chart_compares_with_a_benchmark_and_shows_risk_statistics(cx: &mut TestAppContext) {
    let storage = demo_store();
    let calls = Arc::new(AtomicUsize::new(0));
    let (handle, _) = open_shell_with_market(cx, storage.clone(), flat_prices(calls.clone()));
    cx.run_until_parked();
    let before = calls.load(Ordering::SeqCst);
    cx.simulate_window_resize(handle, size(px(1400.), px(1600.)));
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("4"), cx);
        window.render_frame(cx);
        // 金额视图也有收益与风险，但没有基准列。
        assert!(window.try_find("risk-stats").is_some());
        assert!(window.try_find("risk-drawdown").is_some());
        assert!(window.try_find("trends-legend").is_none());
        window.click("trends-return", cx);
        window.render_frame(cx);
        assert!(window.try_find("trends-return-chart").is_some());
        assert!(window.try_find("trends-legend").is_some());
        assert!(window.try_find("trends-excess").is_none());
        // 菜单第二项是标普 500。
        window.click("trends-benchmark", cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        storage
            .with(|store| store.setting("benchmark").unwrap())
            .flatten()
            .as_deref(),
        Some("^GSPC")
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        before + 1,
        "fetches only the benchmark"
    );
    cx.update(|cx| {
        let book = MarketService::global(cx).read(cx).book().clone();
        let first = LedgerModel::global(cx).read(cx).ledger().snapshots()[0].date();
        assert!(
            book.close_on("^GSPC", first).is_some(),
            "history reaches the first record"
        );
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("trends-excess").is_some());
        assert_eq!(
            window.find("trends-benchmark").label(),
            Some("对比：标普 500")
        );
    })
    .unwrap();
}

/// 在固定行情之外给 QQQ 加上分红和一次拆股。
struct WithEvents {
    prices: Arc<dyn Fetcher>,
    events: Vec<market::CorporateEvent>,
}

impl Fetcher for WithEvents {
    fn fetch(&self, need: &Need) -> Result<Series, FetchError> {
        let mut series = self.prices.fetch(need)?;
        if need.symbol == "QQQ" {
            series.events = self.events.clone();
        }
        Ok(series)
    }
}

#[gpui_kit::test]
fn a_stock_shows_its_dividends_and_warns_about_a_split_after_the_latest_record(
    cx: &mut TestAppContext,
) {
    let today = chrono::Local::now().date_naive();
    let recorded = demo_ledger().latest().unwrap().date();
    assert!(recorded < today, "the demo's latest record is in the past");
    let split = recorded.succ_opt().unwrap();
    let dividend = |days: i64, amount: &str| market::CorporateEvent::Dividend {
        date: today - chrono::Duration::days(days),
        amount: amount.parse().unwrap(),
    };
    let events = vec![
        dividend(400, "0.5"),
        dividend(200, "0.7"),
        dividend(20, "0.8"),
        market::CorporateEvent::Split {
            date: split,
            numerator: Decimal::from(2),
            denominator: Decimal::ONE,
        },
    ];
    let storage = demo_store();
    let (handle, shell) = open_shell_with_market(
        cx,
        storage.clone(),
        Arc::new(WithEvents {
            prices: flat_prices(Arc::new(AtomicUsize::new(0))),
            events,
        }),
    );
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.press(workbench::shortcut!("3"), cx);
    })
    .unwrap();
    shell.update(cx, |shell, cx| shell.quotes_select_for_test("QQQ", cx));
    cx.run_until_parked();
    cx.simulate_window_resize(handle, size(px(1400.), px(2200.)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quote-events").is_some());
        let latest = (today - chrono::Duration::days(20)).to_string();
        assert!(
            window
                .try_find(format!("quote-event-{latest}-dividend"))
                .is_some()
        );
        assert!(
            window
                .try_find(format!("quote-event-{split}-split"))
                .is_some()
        );
        assert!(
            window
                .try_find(format!("quote-split-warning-{split}"))
                .is_some()
        );
    })
    .unwrap();
    // 事件随行情一起缓存，重启后不联网也在。
    let book = storage
        .with(|store| store.load_price_book().unwrap())
        .unwrap();
    let summary = market::dividend_summary(&book, "QQQ", today).unwrap();
    assert_eq!(summary.trailing, "1.5".parse::<Decimal>().unwrap());
    assert_eq!(summary.count, 2);
}

#[gpui_kit::test]
fn the_overview_and_statement_show_dividends_risk_and_the_benchmark(cx: &mut TestAppContext) {
    let today = chrono::Local::now().date_naive();
    let dividend = |days: i64, amount: &str| market::CorporateEvent::Dividend {
        date: today - chrono::Duration::days(days),
        amount: amount.parse().unwrap(),
    };
    let storage = demo_store();
    storage
        .with(|store| store.set_setting("benchmark", "^GSPC"))
        .unwrap()
        .unwrap();
    let (handle, shell) = open_shell_with_market(
        cx,
        storage,
        Arc::new(WithEvents {
            prices: flat_prices(Arc::new(AtomicUsize::new(0))),
            events: vec![dividend(200, "0.7"), dividend(20, "0.8")],
        }),
    );
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("overview-dividends").is_some());
    })
    .unwrap();
    let statement = cx
        .update(|cx| shell.update(cx, |shell, cx| shell.build_statement(cx)))
        .unwrap();
    let section = |title: &str| {
        statement
            .sections
            .iter()
            .find(|section| section.title == title)
            .unwrap_or_else(|| panic!("missing {title}"))
    };
    let risk = section("收益与风险");
    let statement::Block::Table(table) = &risk.blocks[0] else {
        panic!("risk starts with a table");
    };
    let headers: Vec<&str> = table.columns.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(headers, ["指标", "组合", "标普 500"]);
    assert_eq!(table.rows.len(), 5);
    let dividends = section("股息");
    let statement::Block::Table(table) = &dividends.blocks[1] else {
        panic!("dividends list the stocks");
    };
    assert_eq!(table.rows[0][0].text, "QQQ");
    let Ok(fonts) = statement::Fonts::system() else {
        return;
    };
    let bytes = statement::pdf(&statement, &fonts).unwrap();
    if let Ok(path) = std::env::var("STATEMENT_SAMPLE") {
        std::fs::write(path, bytes).unwrap();
    }
}

#[gpui_kit::test]
fn backups_carry_the_watchlist_and_restore_it_on_import(cx: &mut TestAppContext) {
    let storage = Storage::in_memory(None);
    let (handle, shell) = open_shell_with(cx, storage.clone());
    let mut source_store = Store::open_in_memory().unwrap();
    source_store.replace_ledger(&demo_ledger()).unwrap();
    source_store
        .set_setting("followed_quotes", "CNY=X\tUSD/CNY")
        .unwrap();
    source_store.set_setting("benchmark", "^HSI").unwrap();
    let json = source_store.export_full_json().unwrap();
    cx.update_window(handle, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            shell.import_text("备份.json", json, window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    let setting = |key: &str| storage.with(|store| store.setting(key).unwrap()).flatten();
    assert_eq!(
        setting("followed_quotes").as_deref(),
        Some("CNY=X\tUSD/CNY")
    );
    assert_eq!(setting("benchmark").as_deref(), Some("^HSI"));

    // 导出时带上。
    let exported = cx
        .update(|cx| shell.read(cx).backup_json(cx))
        .expect("a saved ledger exports");
    assert_eq!(
        store::Store::stage_full_json(&exported)
            .unwrap()
            .1
            .setting("benchmark")
            .unwrap()
            .as_deref(),
        Some("^HSI")
    );
}

#[gpui_kit::test]
fn full_backup_restores_tools_and_settings_without_a_ledger(cx: &mut TestAppContext) {
    let storage = Storage::in_memory(None);
    let (handle, shell) = open_shell_with(cx, storage.clone());
    let tools = tools_model(cx);
    let subscription = demo_subscriptions(chrono::Local::now().date_naive()).remove(0);
    cx.update(|cx| {
        tools.update(cx, |model, cx| {
            model.add_liability(subscription, cx).unwrap();
        });
        Preferences::global(cx).update(cx, |model, cx| model.set_appearance(Appearance::Dark, cx));
    });
    let json = cx.update(|cx| shell.read(cx).backup_json(cx)).unwrap();
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.start_demo(cx));
    });
    cx.run_until_parked();
    let demo_export = cx.update(|cx| shell.read(cx).backup_json(cx)).unwrap();
    let (_, staged) = Store::stage_full_json(&demo_export).unwrap();
    assert!(staged.load_ledger().unwrap().is_empty());
    assert_eq!(staged.tool_items("liabilities").unwrap().len(), 1);
    cx.update(|cx| {
        Preferences::global(cx).update(cx, |model, cx| model.set_appearance(Appearance::Light, cx))
    });
    cx.update_window(handle, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            shell.run_import("backup.json", &json, window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(LedgerModel::global(cx).read(cx).source(), DataSource::Empty);
        assert_eq!(recurring_count(tools.read(cx).data()), 1);
        assert_eq!(
            Preferences::global(cx).read(cx).appearance(),
            Appearance::Dark
        );
    });
}
