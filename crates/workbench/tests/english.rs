//! 英文界面：每个页面都不该露出中文。
//!
//! 界面语言是进程级的，所以英文测试单独成一个测试程序，不和中文的 `ui.rs` 混在一起。

use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions, px, size,
};
use market::{FetchError, Fetcher, Need, Series};
use workbench::{Destination, Language, Preferences, Shell, Storage};

/// 没有网络：每次请求都失败，页面上的「缺价」「无行情」也要是英文。
struct Offline;

impl Fetcher for Offline {
    fn fetch(&self, _: &Need) -> Result<Series, FetchError> {
        Err(FetchError::Network("offline in tests".to_owned()))
    }
}

/// 界面语言是进程级的：这几个测试一个接一个跑，免得互相切换语言。
static LANGUAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    LANGUAGE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, '\u{3000}'..='\u{303f}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')
    })
}

fn open_in(
    cx: &mut TestAppContext,
    language: Language,
) -> (gpui_kit::AnyWindowHandle, Entity<Shell>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        workbench::init_with(cx, Storage::in_memory(None), Arc::new(Offline));
        Preferences::global(cx)
            .update(cx, |preferences, cx| preferences.set_language(language, cx));
    });
    let (handle, shell) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1400.), px(1000.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Shell::new(window, cx)),
        )
        .expect("open test window")
    });
    // 演示数据按当前语言建，账户和物品名字也是英文。
    cx.update(|cx| shell.update(cx, |shell, cx| shell.start_demo(cx)));
    cx.run_until_parked();
    (handle, shell)
}

/// 当前页面上所有可读的文字：标签、说明、占位符、取值。
fn visible_texts(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window
            .elements()
            .into_iter()
            .flat_map(|element| {
                [
                    element.label(),
                    element.description(),
                    element.placeholder(),
                    element.value(),
                ]
                .into_iter()
                .flatten()
                .map(str::to_owned)
                .collect::<Vec<_>>()
            })
            .collect()
    })
    .unwrap()
}

const PAGES: [Destination; 13] = [
    Destination::Overview,
    Destination::Assets,
    Destination::Quotes,
    Destination::Analysis,
    Destination::Records,
    Destination::Savings,
    Destination::Items,
    Destination::Subscriptions,
    Destination::Liabilities,
    Destination::Gifts,
    Destination::CashFlow,
    Destination::Statement,
    Destination::Settings,
];

#[gpui_kit::test]
fn no_page_shows_chinese_in_english(cx: &mut TestAppContext) {
    let _serial = one_at_a_time();
    let (handle, shell) = open_in(cx, Language::English);
    let mut chinese = Vec::new();
    for page in PAGES {
        cx.update(|cx| shell.update(cx, |shell, cx| shell.show(page, cx)));
        cx.run_until_parked();
        let texts = visible_texts(cx, handle);
        assert!(!texts.is_empty(), "{page:?} has no readable text");
        chinese.extend(
            texts
                .into_iter()
                .filter(|text| has_cjk(text))
                // 语言选项里的「简体中文」「繁體中文」本来就用各自的文字写。
                .filter(|text| text != "简体中文" && text != "繁體中文") // i18n-ignore
                .map(|text| format!("{page:?}: {text}")),
        );
    }
    assert!(chinese.is_empty(), "{}", chinese.join("\n"));
}

#[gpui_kit::test]
fn the_statement_is_entirely_english(cx: &mut TestAppContext) {
    let _serial = one_at_a_time();
    let (_handle, shell) = open_in(cx, Language::English);
    let statement = cx
        .update(|cx| shell.update(cx, |shell, cx| shell.build_statement(cx)))
        .unwrap();
    let text = format!("{statement:?}");
    let chinese: Vec<&str> = text.lines().filter(|line| has_cjk(line)).collect();
    assert!(!has_cjk(&text), "{}", chinese.join("\n"));
    assert_eq!(statement.title, "Asset Statement");
}

#[gpui_kit::test]
fn switching_the_language_relabels_the_open_window(cx: &mut TestAppContext) {
    let _serial = one_at_a_time();
    let (handle, shell) = open_in(cx, Language::English);
    cx.update(|cx| shell.update(cx, |shell, cx| shell.show(Destination::Settings, cx)));
    cx.run_until_parked();
    let english = visible_texts(cx, handle);
    assert!(english.iter().any(|text| text == "Overview"));

    cx.update(|cx| {
        Preferences::global(cx).update(cx, |preferences, cx| {
            preferences.set_language(Language::TraditionalChinese, cx)
        });
    });
    cx.run_until_parked();
    let traditional = visible_texts(cx, handle);
    assert!(traditional.iter().any(|text| text == "總覽")); // i18n-ignore
    assert!(!traditional.iter().any(|text| text == "Overview"));
    assert_eq!(
        cx.update(|cx| Preferences::global(cx).read(cx).language()),
        Language::TraditionalChinese
    );
}
