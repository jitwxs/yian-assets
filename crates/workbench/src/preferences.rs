use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use rust_i18n::t;

use crate::storage::Storage;

/// 外观：跟随系统，或固定浅色 / 深色。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    /// 存进设置里的稳定标识。
    pub fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Self::System, Self::Light, Self::Dark]
            .into_iter()
            .find(|appearance| appearance.code() == code)
    }

    pub fn label(self) -> gpui_kit::SharedString {
        match self {
            Self::System => t!("settings.appearance.system"),
            Self::Light => t!("settings.appearance.light"),
            Self::Dark => t!("settings.appearance.dark"),
        }
        .into()
    }

    /// 在三种外观之间循环。
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }
}

/// 界面语言：跟随系统，或固定为某一种。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    System,
    SimplifiedChinese,
    TraditionalChinese,
    English,
}

impl Language {
    pub const ALL: [Language; 4] = [
        Self::System,
        Self::SimplifiedChinese,
        Self::TraditionalChinese,
        Self::English,
    ];

    /// 存进设置里的稳定标识。固定语言时就是它的 locale。
    pub fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::SimplifiedChinese => crate::i18n::SIMPLIFIED_CHINESE,
            Self::TraditionalChinese => crate::i18n::TRADITIONAL_CHINESE,
            Self::English => crate::i18n::ENGLISH,
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    /// 设置页里的名字。具体语言总用它自己的文字写，换错了语言也认得出来。
    pub fn label(self) -> gpui_kit::SharedString {
        match self {
            Self::System => t!("settings.language.system").into(),
            Self::SimplifiedChinese => "简体中文".into(), // i18n-ignore
            Self::TraditionalChinese => "繁體中文".into(), // i18n-ignore
            Self::English => "English".into(),
        }
    }

    /// 实际使用的 locale；跟随系统时按系统语言选。
    pub fn locale(self, system: &'static str) -> &'static str {
        match self {
            Self::System => system,
            fixed => fixed.code(),
        }
    }
}

/// 计价货币：所有金额折算到它来展示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayCurrency {
    #[default]
    Cny,
    Usd,
    Sgd,
}

impl DisplayCurrency {
    /// 可选的计价货币，按菜单里的顺序。
    pub const ALL: [DisplayCurrency; 3] = [Self::Cny, Self::Usd, Self::Sgd];

    pub fn fiat(self) -> ledger::Fiat {
        match self {
            Self::Cny => ledger::Fiat::Cny,
            Self::Usd => ledger::Fiat::Usd,
            Self::Sgd => ledger::Fiat::Sgd,
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|currency| currency.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Cny => "CNY",
            Self::Usd => "USD",
            Self::Sgd => "SGD",
        }
    }
}

/// 涨跌的配色。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RiseColor {
    /// 红涨绿跌。
    #[default]
    RedUp,
    /// 绿涨红跌。
    GreenUp,
}

impl RiseColor {
    pub const ALL: [RiseColor; 2] = [Self::RedUp, Self::GreenUp];

    pub fn code(self) -> &'static str {
        match self {
            Self::RedUp => "red-up",
            Self::GreenUp => "green-up",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.code() == code)
    }

    pub fn label(self) -> gpui_kit::SharedString {
        match self {
            Self::RedUp => t!("settings.rise_color.red_up"),
            Self::GreenUp => t!("settings.rise_color.green_up"),
        }
        .into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferencesEvent {
    AppearanceChanged,
    LanguageChanged,
    PrivacyChanged,
    CurrencyChanged,
    /// 涨跌配色、自动遮挡、备份提醒、解锁验证这些只影响显示或提示的开关。
    OptionsChanged,
}

const APPEARANCE_KEY: &str = "appearance";
const LANGUAGE_KEY: &str = "language";
const CURRENCY_KEY: &str = "currency";
const RISE_COLOR_KEY: &str = "rise_color";
const HIDE_ON_BLUR_KEY: &str = "hide_on_blur";
const BACKUP_REMINDER_KEY: &str = "backup_reminder";
const REQUIRE_AUTH_KEY: &str = "require_auth";
const FOLLOWED_QUOTES_KEY: &str = "followed_quotes";
const BENCHMARK_KEY: &str = "benchmark";

/// 手动关注的一个 Yahoo Finance 行情。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FollowedQuote {
    pub symbol: String,
    /// 搜索结果里的名称；不知道时与代码相同。
    pub name: String,
}

impl FollowedQuote {
    /// 每行一个：`代码<Tab>名称`，名称与代码相同时省略。
    fn from_line(line: &str) -> Option<Self> {
        let (symbol, name) = line.split_once('\t').unwrap_or((line, line));
        let symbol = symbol.trim();
        let name = name.trim();
        (!symbol.is_empty()).then(|| Self {
            symbol: symbol.to_owned(),
            name: if name.is_empty() { symbol } else { name }.to_owned(),
        })
    }

    fn to_line(&self) -> String {
        if self.name == self.symbol {
            self.symbol.clone()
        } else {
            format!("{}\t{}", self.symbol, self.name)
        }
    }
}

/// 用户偏好。外观和计价货币存在本机；隐私模式每次启动都默认开启，不保存。
pub struct Preferences {
    appearance: Appearance,
    language: Language,
    amounts_hidden: bool,
    currency: DisplayCurrency,
    rise_color: RiseColor,
    hide_on_blur: bool,
    backup_reminder: bool,
    require_auth: bool,
    /// 按代码排序。
    followed_quotes: Vec<FollowedQuote>,
    /// 走势页对比的基准（Yahoo 代码）。
    benchmark: Option<String>,
    storage: Storage,
}

impl EventEmitter<PreferencesEvent> for Preferences {}

impl Preferences {
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        *self = Self::new(self.storage.clone());
        cx.emit(PreferencesEvent::AppearanceChanged);
        cx.emit(PreferencesEvent::LanguageChanged);
        cx.emit(PreferencesEvent::CurrencyChanged);
        cx.emit(PreferencesEvent::PrivacyChanged);
        cx.emit(PreferencesEvent::OptionsChanged);
        cx.notify();
    }
    pub fn new(storage: Storage) -> Self {
        let read = |key: &str| {
            storage
                .with(|store| store.setting(key).ok().flatten())
                .flatten()
        };
        Self {
            appearance: read(APPEARANCE_KEY)
                .and_then(|code| Appearance::from_code(&code))
                .unwrap_or_default(),
            language: read(LANGUAGE_KEY)
                .and_then(|code| Language::from_code(&code))
                .unwrap_or_default(),
            amounts_hidden: true,
            currency: read(CURRENCY_KEY)
                .and_then(|code| DisplayCurrency::from_code(&code))
                .unwrap_or_default(),
            rise_color: read(RISE_COLOR_KEY)
                .and_then(|code| RiseColor::from_code(&code))
                .unwrap_or_default(),
            hide_on_blur: read(HIDE_ON_BLUR_KEY).is_none_or(|value| value == "1"),
            backup_reminder: read(BACKUP_REMINDER_KEY).is_none_or(|value| value == "1"),
            require_auth: read(REQUIRE_AUTH_KEY).is_some_and(|value| value == "1"),
            followed_quotes: read(FOLLOWED_QUOTES_KEY)
                .map(|value| value.lines().filter_map(FollowedQuote::from_line).collect())
                .unwrap_or_default(),
            benchmark: read(BENCHMARK_KEY).filter(|symbol| !symbol.is_empty()),
            storage,
        }
    }

    fn save(&self, key: &str, value: &str) {
        // 偏好丢了不影响账本，所以只提示，不打断操作。
        if let Some(Err(error)) = self.storage.with(|store| store.set_setting(key, value)) {
            eprintln!("cannot save setting {key}: {error}");
        }
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    pub(crate) fn benchmark(&self) -> Option<&str> {
        self.benchmark.as_deref()
    }

    pub(crate) fn set_benchmark(&mut self, symbol: Option<String>, cx: &mut Context<Self>) {
        if self.benchmark == symbol {
            return;
        }
        self.save(BENCHMARK_KEY, symbol.as_deref().unwrap_or(""));
        self.benchmark = symbol;
        cx.emit(PreferencesEvent::OptionsChanged);
        cx.notify();
    }

    /// 导入备份时整体换掉关注列表和对比基准。
    pub(crate) fn replace_watchlist(
        &mut self,
        watchlist: ledger::backup::Watchlist,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut quotes: Vec<FollowedQuote> = watchlist
            .followed
            .into_iter()
            .map(|quote| FollowedQuote {
                symbol: quote.symbol,
                name: quote.name,
            })
            .collect();
        quotes.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        quotes.dedup_by(|a, b| a.symbol == b.symbol);
        let benchmark = watchlist.benchmark.unwrap_or_default();
        self.storage
            .with(|store| store.set_setting(BENCHMARK_KEY, &benchmark))
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())?;
        self.benchmark = (!benchmark.is_empty()).then_some(benchmark);
        self.save_followed_quotes(quotes, cx)
    }

    pub(crate) fn followed_quotes(&self) -> &[FollowedQuote] {
        &self.followed_quotes
    }

    /// 手动关注一个行情。已经关注的只更新名称。
    pub(crate) fn follow_quote(
        &mut self,
        quote: FollowedQuote,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut quotes = self.followed_quotes.clone();
        match quotes.binary_search_by(|entry| entry.symbol.cmp(&quote.symbol)) {
            Ok(index) if quotes[index] == quote => return Ok(()),
            Ok(index) => quotes[index] = quote,
            Err(index) => quotes.insert(index, quote),
        }
        self.save_followed_quotes(quotes, cx)
    }

    pub(crate) fn unfollow_quote(
        &mut self,
        symbol: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut quotes = self.followed_quotes.clone();
        let Ok(index) = quotes.binary_search_by(|entry| entry.symbol.as_str().cmp(symbol)) else {
            return Ok(());
        };
        quotes.remove(index);
        self.save_followed_quotes(quotes, cx)
    }

    fn save_followed_quotes(
        &mut self,
        quotes: Vec<FollowedQuote>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let value = quotes
            .iter()
            .map(FollowedQuote::to_line)
            .collect::<Vec<_>>()
            .join("\n");
        self.storage
            .with(|store| store.set_setting(FOLLOWED_QUOTES_KEY, &value))
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())?;
        self.followed_quotes = quotes;
        cx.emit(PreferencesEvent::OptionsChanged);
        cx.notify();
        Ok(())
    }

    pub fn amounts_hidden(&self) -> bool {
        self.amounts_hidden
    }

    pub fn currency(&self) -> DisplayCurrency {
        self.currency
    }

    pub fn rise_color(&self) -> RiseColor {
        self.rise_color
    }

    /// 离开应用时是否自动遮挡金额。
    pub fn hide_on_blur(&self) -> bool {
        self.hide_on_blur
    }

    pub fn backup_reminder(&self) -> bool {
        self.backup_reminder
    }

    /// 显示金额前是否要先验证身份。只在平台提供验证时才有意义。
    pub fn require_auth(&self) -> bool {
        self.require_auth
    }

    pub fn set_rise_color(&mut self, color: RiseColor, cx: &mut Context<Self>) {
        if self.rise_color != color {
            self.rise_color = color;
            self.save(RISE_COLOR_KEY, color.code());
            cx.emit(PreferencesEvent::OptionsChanged);
            cx.notify();
        }
    }

    pub fn set_hide_on_blur(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.hide_on_blur != on {
            self.hide_on_blur = on;
            self.save(HIDE_ON_BLUR_KEY, if on { "1" } else { "0" });
            cx.emit(PreferencesEvent::OptionsChanged);
            cx.notify();
        }
    }

    pub fn set_backup_reminder(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.backup_reminder != on {
            self.backup_reminder = on;
            self.save(BACKUP_REMINDER_KEY, if on { "1" } else { "0" });
            cx.emit(PreferencesEvent::OptionsChanged);
            cx.notify();
        }
    }

    pub fn set_require_auth(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.require_auth != on {
            self.require_auth = on;
            self.save(REQUIRE_AUTH_KEY, if on { "1" } else { "0" });
            cx.emit(PreferencesEvent::OptionsChanged);
            cx.notify();
        }
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// 换界面语言：立即切换 locale 并重绘所有窗口。
    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.language != language {
            self.language = language;
            self.save(LANGUAGE_KEY, language.code());
            crate::i18n::apply(language, cx);
            cx.emit(PreferencesEvent::LanguageChanged);
            cx.notify();
        }
    }

    pub fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        if self.appearance != appearance {
            self.appearance = appearance;
            self.save(APPEARANCE_KEY, appearance.code());
            cx.emit(PreferencesEvent::AppearanceChanged);
            cx.notify();
        }
    }

    pub fn set_amounts_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.amounts_hidden != hidden {
            self.amounts_hidden = hidden;
            cx.emit(PreferencesEvent::PrivacyChanged);
            cx.notify();
        }
    }

    pub fn set_currency(&mut self, currency: DisplayCurrency, cx: &mut Context<Self>) {
        if self.currency != currency {
            self.currency = currency;
            self.save(CURRENCY_KEY, currency.code());
            cx.emit(PreferencesEvent::CurrencyChanged);
            cx.notify();
        }
    }

    /// 全局偏好实体。
    pub fn global(cx: &App) -> Entity<Preferences> {
        cx.global::<GlobalPreferences>().0.clone()
    }
}

struct GlobalPreferences(Entity<Preferences>);

impl Global for GlobalPreferences {}

pub(crate) fn install(cx: &mut App, storage: &Storage) {
    let preferences = cx.new(|_| Preferences::new(storage.clone()));
    let language = preferences.read(cx).language();
    cx.set_global(GlobalPreferences(preferences));
    crate::i18n::apply(language, cx);
}
