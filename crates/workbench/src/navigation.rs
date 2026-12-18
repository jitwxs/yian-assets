use gpui_kit::assets::IconName;
use rust_i18n::t;

/// 侧栏里的目的地。名词，不加「管理」「页面」之类的后缀。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Destination {
    Overview,
    Assets,
    Quotes,
    Analysis,
    Records,
    Savings,
    Items,
    Subscriptions,
    Liabilities,
    Gifts,
    CashFlow,
    Statement,
    Settings,
}

impl Destination {
    /// 侧栏顶部的五个页面。
    pub const MAIN: [Destination; 5] = [
        Self::Overview,
        Self::Assets,
        Self::Quotes,
        Self::Analysis,
        Self::Records,
    ];

    /// 侧栏里的工具页面。
    pub const TOOLS: [Destination; 6] = [
        Self::Savings,
        Self::Items,
        Self::Subscriptions,
        Self::Liabilities,
        Self::Gifts,
        Self::CashFlow,
    ];

    /// 命令面板里列出的全部页面。
    pub const ALL: [Destination; 13] = [
        Self::Overview,
        Self::Assets,
        Self::Quotes,
        Self::Analysis,
        Self::Records,
        Self::Savings,
        Self::Items,
        Self::Subscriptions,
        Self::Liabilities,
        Self::Gifts,
        Self::CashFlow,
        Self::Statement,
        Self::Settings,
    ];

    pub fn label(self) -> gpui_kit::SharedString {
        match self {
            Self::Overview => t!("nav.overview"),
            Self::Assets => t!("nav.assets"),
            Self::Quotes => t!("nav.quotes"),
            Self::Analysis => t!("nav.analysis"),
            Self::Records => t!("nav.records"),
            Self::Savings => t!("nav.savings"),
            Self::Items => t!("nav.items"),
            Self::Subscriptions => t!("nav.subscriptions"),
            Self::Liabilities => t!("nav.liabilities"),
            Self::Gifts => t!("nav.gifts"),
            Self::CashFlow => t!("nav.cash_flow"),
            Self::Statement => t!("nav.statement"),
            Self::Settings => t!("nav.settings"),
        }
        .into()
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Overview => IconName::LayoutDashboard,
            Self::Assets => IconName::Wallet,
            Self::Quotes => IconName::ChartCandlestick,
            Self::Analysis => IconName::ChartLine,
            Self::Records => IconName::NotebookTabs,
            Self::Savings => IconName::PiggyBank,
            Self::Items => IconName::Package,
            Self::Subscriptions => IconName::Receipt,
            Self::Liabilities => IconName::Landmark,
            Self::Gifts => IconName::Gift,
            Self::CashFlow => IconName::ArrowRightLeft,
            Self::Statement => IconName::FileText,
            Self::Settings => IconName::Settings,
        }
    }

    /// 侧栏子项的 id。
    pub fn nav_id(self) -> &'static str {
        match self {
            Self::Overview => "nav-overview",
            Self::Assets => "nav-assets",
            Self::Quotes => "nav-quotes",
            Self::Analysis => "nav-analysis",
            Self::Records => "nav-records",
            Self::Savings => "nav-savings",
            Self::Items => "nav-items",
            Self::Subscriptions => "nav-subscriptions",
            Self::Liabilities => "nav-liabilities",
            Self::Gifts => "nav-gifts",
            Self::CashFlow => "nav-cash-flow",
            Self::Statement => "nav-statement",
            Self::Settings => "nav-settings",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AssetSource as _;

    /// 图标不在应用自带的图标里，也不在组件库默认打包的图标里，侧栏就是空白。
    #[test]
    fn every_destination_icon_is_bundled() {
        for destination in Destination::ALL {
            let path = destination.icon().path();
            assert!(
                crate::Assets.load(&path).unwrap().is_some(),
                "{destination:?}: {path}"
            );
        }
    }
}
