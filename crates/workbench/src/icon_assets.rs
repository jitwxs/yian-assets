use std::borrow::Cow;

use gpui_kit::assets::icon_assets;
use gpui_kit::{AssetSource, Result, SharedString};

// 应用使用的额外 Lucide 图标。
icon_assets!(
    AppIcons,
    [
        ArrowRightLeft,
        Bell,
        Bitcoin,
        CalendarClock,
        CreditCard,
        House,
        Repeat,
        ShieldCheck,
        ChartLine,
        ChartCandlestick,
        Gem,
        Gift,
        Landmark,
        NotebookTabs,
        Package,
        PiggyBank,
        Receipt,
        Wallet,
        Wrench
    ]
);

const ITEM_ICONS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/item_icons.rs"));

fn item_icon(path: &str) -> Option<&'static (&'static str, &'static [u8])> {
    ITEM_ICONS
        .binary_search_by_key(&path, |&(name, _)| name)
        .ok()
        .map(|index| &ITEM_ICONS[index])
}

pub(crate) fn item_icon_path(key: &str) -> Option<&'static str> {
    item_icon(&format!("item-icons/{key}.png")).map(|&(path, _)| path)
}

/// 应用的资源：先找自带的图标，再回退到 gpui-kit 的默认图标。
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(&(_, bytes)) = item_icon(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        match AppIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = AppIcons.list(path)?;
        paths.extend(gpui_kit::assets::Assets.list(path)?);
        paths.extend(
            ITEM_ICONS
                .iter()
                .filter(|(name, _)| name.starts_with(path))
                .map(|&(name, _)| SharedString::from(name)),
        );
        Ok(paths)
    }
}
