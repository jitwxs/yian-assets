//! 界面语言：简体中文、繁体中文、英文。
//!
//! 文案按用途起键名，放在 `locales/*.yml`，用 `rust_i18n::t!` 取。当前语言是进程级的全局状态
//! （和 GPUI Kit 组件共用），换语言后要重绘窗口、更新缓存在实体里的文字（比如输入框的占位符）。

use std::sync::Once;

use gpui_kit::{App, Global};

use crate::preferences::Language;

pub const SIMPLIFIED_CHINESE: &str = "zh-CN";
pub const TRADITIONAL_CHINESE: &str = "zh-TW";
pub const ENGLISH: &str = "en";

/// 跟随系统时用的语言。
struct SystemLocale(&'static str);

impl Global for SystemLocale {}

/// 把应用的翻译接到 GPUI Kit 组件的翻译前面。必须在 `gpui_kit::init` 之前调用；重复调用无效果。
pub fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        use gpui_kit::component as gpui_component;
        rust_i18n::extend!(gpui_component);
    });
}

/// 系统语言对应的界面语言：繁体中文地区用繁体，其他中文用简体，其余用英文。
pub fn locale_for(system: &str) -> &'static str {
    let lower = system.to_ascii_lowercase();
    if !lower.starts_with("zh") {
        ENGLISH
    } else if ["hant", "tw", "hk", "mo"]
        .iter()
        .any(|tag| lower.split(['-', '_']).any(|part| part == *tag))
    {
        TRADITIONAL_CHINESE
    } else {
        SIMPLIFIED_CHINESE
    }
}

/// 本机系统语言。
pub fn system_locale() -> &'static str {
    sys_locale::get_locale().map_or(ENGLISH, |locale| locale_for(&locale))
}

pub(crate) fn set_system_locale(locale: &'static str, cx: &mut App) {
    cx.set_global(SystemLocale(locale));
}

/// 切换到这个语言，并重绘所有窗口。
pub(crate) fn apply(language: Language, cx: &mut App) {
    let system = cx
        .try_global::<SystemLocale>()
        .map_or(SIMPLIFIED_CHINESE, |s| s.0);
    gpui_kit::component::set_locale(language.locale(system));
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_languages_map_to_the_three_interface_languages() {
        assert_eq!(locale_for("zh-Hans-CN"), SIMPLIFIED_CHINESE);
        assert_eq!(locale_for("zh-CN"), SIMPLIFIED_CHINESE);
        assert_eq!(locale_for("zh-SG"), SIMPLIFIED_CHINESE);
        assert_eq!(locale_for("zh-Hant-TW"), TRADITIONAL_CHINESE);
        assert_eq!(locale_for("zh_HK"), TRADITIONAL_CHINESE);
        assert_eq!(locale_for("zh-Hant"), TRADITIONAL_CHINESE);
        assert_eq!(locale_for("en-US"), ENGLISH);
        assert_eq!(locale_for("ja-JP"), ENGLISH);
    }
}
