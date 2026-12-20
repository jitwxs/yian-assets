//! 工作台：窗口外壳、导航、命令与全局偏好。
//!
//! 各功能页面后续会拆成独立 crate，这里只负责把它们组装进同一个窗口。

mod actions;
mod ai_import;
mod assets;
mod daily_backup;
mod data_flow;
mod editor;
mod format;
mod holding_sheet;
mod i18n;
mod icon_assets;
mod ledger_model;
mod map_view;
mod market_service;
mod navigation;
mod notices_model;
mod overview;
mod pages;
mod palette;
mod platform;
mod poster_export;
mod preferences;
mod profit_calendar;
mod quotes;
mod settings;
mod shell;
mod snapshots;
mod statement;
mod statement_preview;
mod storage;
mod tools;
mod tools_model;
mod trends;
mod ui;
mod update;
mod valuations;

pub use icon_assets::Assets;
pub use ledger_model::{DataSource, ImportError, ImportSummary, LedgerEvent, LedgerModel};
pub use market_service::{MarketEvent, MarketService, MarketStatus};
pub use navigation::Destination;
pub use notices_model::{NoticesEvent, NoticesModel};
pub use platform::{Authenticator, set_authenticator};
pub use preferences::{
    Appearance, DisplayCurrency, Language, Preferences, PreferencesEvent, RiseColor,
};
pub use shell::Shell;
pub use storage::Storage;
pub use tools::Target;
pub use tools_model::{Stored, ToolsEvent, ToolsModel};
pub use trends::{ChartKind, TrendsTab};

use gpui_kit::{App, Bounds, WindowBounds, WindowOptions, px, size};

rust_i18n::i18n!("locales", fallback = "en");

use gpui_kit::{AppContext as _, component::TitleBar};
pub use i18n::{register as register_translations, system_locale};

pub(crate) const APP_NAME: &str = "Yian Assets";
const APP_ID: &str = "app.yian.assets";

/// 窗口能让主要任务继续工作的最小尺寸。
const MIN_WINDOW_WIDTH: f32 = 960.0;
const MIN_WINDOW_HEIGHT: f32 = 640.0;

/// 打开本机数据库，注册全局状态与快捷键。必须在 `gpui_kit::init` 之后、打开窗口之前调用。
pub fn init(cx: &mut App) {
    cx.set_global(daily_backup::ConfigPath(
        store::Store::data_dir().map(|dir| dir.join("daily-backup.json")),
    ));
    i18n::set_system_locale(i18n::system_locale(), cx);
    init_with(
        cx,
        Storage::open_default(),
        std::sync::Arc::new(market::Client::new()),
    );
}

/// 同 [`init`]，但使用给定的存储和行情来源。测试用内存数据库和假行情，避免碰到真实数据和网络。
/// 没有先设系统语言时，「跟随系统」按简体中文。
pub fn init_with(cx: &mut App, storage: Storage, fetcher: std::sync::Arc<dyn market::Fetcher>) {
    i18n::register();
    ui::theme::install(cx);
    preferences::install(cx, &storage);
    market_service::install(cx, storage.clone(), fetcher);
    tools_model::install(cx, storage.clone());
    notices_model::install(cx, storage.clone());
    ledger_model::install(cx, storage);
    valuations::install(cx);
    actions::install(cx);
    assets::install(cx);
}

/// 初始化并打开主窗口。
pub fn launch(cx: &mut App) {
    cx.set_app_identity(APP_ID, APP_NAME);
    init(cx);

    let bounds = Bounds::centered(None, size(px(1200.0), px(780.0)), cx);
    let options = WindowOptions {
        app_id: Some(APP_ID.to_owned()),
        titlebar: Some(gpui_kit::TitlebarOptions {
            title: Some(APP_NAME.into()),
            ..TitleBar::title_bar_options()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
        ..TitleBar::window_options()
    };

    gpui_kit::open_window(options, cx, |window, cx| {
        let shell = cx.new(|cx| Shell::new(window, cx));
        shell.update(cx, |shell, cx| shell.check_updates(cx));
        shell
    })
    .expect("failed to open the main window");
}
