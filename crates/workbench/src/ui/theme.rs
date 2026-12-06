use gpui_kit::App;
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeRegistry};

const THEMES: &str = include_str!("theme.json");

pub(crate) fn install(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    registry
        .load_themes_from_str(THEMES)
        .expect("invalid bundled themes");
    let light = registry.themes()["Yian Assets Light"].clone();
    let dark = registry.themes()["Yian Assets Dark"].clone();
    let mode = cx.theme().mode;
    Theme::update(cx, move |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    Theme::change(mode, None, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn bundled_modes_keep_surfaces_and_all_asset_colors_distinct(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            install(cx);
            for mode in [
                gpui_kit::component::ThemeMode::Light,
                gpui_kit::component::ThemeMode::Dark,
            ] {
                Theme::change(mode, None, cx);
                let theme = cx.theme();
                assert_eq!(theme.mode, mode);
                assert_ne!(theme.background, theme.secondary);
                assert_ne!(theme.secondary, theme.list_active);
                assert_ne!(theme.secondary, theme.popover);
                assert_ne!(theme.secondary, theme.accent);
                assert_eq!(theme.secondary, theme.sidebar);
                let colors = [
                    theme.chart_1,
                    theme.chart_2,
                    theme.chart_3,
                    theme.chart_4,
                    theme.chart_5,
                    theme.yellow,
                    theme.muted_foreground,
                ];
                for (index, color) in colors.iter().enumerate() {
                    assert!(!colors[..index].contains(color));
                }
            }
        });
    }
}
