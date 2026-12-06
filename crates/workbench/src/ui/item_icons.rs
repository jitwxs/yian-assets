use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::{App, Div, Hsla, ParentElement as _, Styled as _, img, px};
use ledger::{Account, AccountKind, FormKind, Holding};

use super::{AssetClass, asset_class_color};
use crate::icon_assets::item_icon_path;

const INSTITUTIONS: &[(&str, &[&str])] = &[
    (
        "bochk",
        &["中银香港", "中国银行香港", "boc hong kong", "bochk"],
    ),
    ("cmb", &["招商银行", "招行", "china merchants bank", "cmb"]),
    ("icbc", &["工商银行", "工行", "icbc"]),
    ("boc", &["中国银行", "中行", "bank of china", "boc"]),
    ("ccb", &["建设银行", "建行", "ccb"]),
    (
        "abc",
        &["农业银行", "农行", "agricultural bank of china", "abc"],
    ),
    (
        "bocom",
        &["交通银行", "交行", "bank of communications", "bocom"],
    ),
    ("cmbc", &["民生银行", "cmbc"]),
    ("cib", &["兴业银行", "cib"]),
    ("pingan", &["平安银行", "ping an bank", "ping an"]),
    ("cgb", &["广发银行", "cgb"]),
    ("spdb", &["浦发银行", "上海浦东发展银行", "spdb"]),
    ("ceb", &["光大银行", "ceb"]),
    ("psbc", &["邮储银行", "邮政储蓄", "psbc"]),
    (
        "cncbi",
        &[
            "信银国际",
            "信銀國際",
            "中信银行国际",
            "中信银行（国际）",
            "中信銀行（國際）",
            "citic bank international",
            "cncbi",
        ],
    ),
    ("citic", &["中信银行", "citic bank", "citic"]),
    ("bosh", &["上海银行", "bank of shanghai"]),
    ("bob", &["北京银行", "bank of beijing"]),
    ("njcb", &["南京银行", "bank of nanjing", "njcb"]),
    ("nbcb", &["宁波银行", "bank of ningbo", "nbcb"]),
    ("hxb", &["华夏银行", "hua xia bank"]),
    ("czb", &["浙商银行", "czbank"]),
    ("jsbank", &["江苏银行", "bank of jiangsu"]),
    ("hzcb", &["杭州银行", "bank of hangzhou"]),
    ("gzcb", &["广州银行", "bank of guangzhou"]),
    ("hfbank", &["恒丰银行", "恒豐銀行", "hengfeng bank"]),
    ("wzbank", &["温州银行", "溫州銀行", "bank of wenzhou"]),
    ("gjj", &["住房公积金", "公积金", "公積金"]),
    ("hsbc", &["汇丰", "滙豐", "hsbc"]),
    ("hangseng", &["恒生银行", "恒生銀行", "hang seng"]),
    ("sc", &["渣打", "standard chartered"]),
    ("dbs", &["星展", "dbs", "posb"]),
    ("ocbc", &["华侨银行", "華僑銀行", "ocbc"]),
    ("uob", &["大华银行", "大華銀行", "uob"]),
    ("citi", &["花旗", "citi", "citibank"]),
    ("bea", &["东亚银行", "東亞銀行", "bank of east asia"]),
    ("za", &["众安银行", "眾安銀行", "za bank", "za"]),
    ("livi", &["理慧银行", "理慧銀行", "livi"]),
    ("alipay", &["支付宝", "支付寶", "alipay"]),
    ("wechat", &["微信", "wechat", "weixin"]),
    ("paypal", &["paypal"]),
    ("futu", &["富途", "futu", "moomoo"]),
    ("tiger", &["老虎证券", "tiger brokers", "tiger"]),
    ("ibkr", &["盈透", "interactive brokers", "ibkr"]),
    ("longbridge", &["长桥", "長橋", "longbridge"]),
    ("schwab", &["嘉信", "charles schwab", "schwab"]),
    ("okx", &["欧易", "歐易", "okx", "okex"]),
    ("binance", &["币安", "幣安", "binance"]),
    ("coinbase", &["coinbase"]),
    ("kraken", &["kraken"]),
    ("bybit", &["bybit"]),
    ("bitget", &["bitget"]),
    ("gate", &["gate.io", "gate.com", "gate"]),
];

/// 黄金账户和黄金持仓共用的图标。
const GOLD: &str = "gold";

const FUND_ISSUERS: &[(&str, &str)] = &[
    ("国泰", "fund-guotai"),
    ("华安", "fund-huaan"),
    ("易方达", "fund-efund"),
    ("广发", "fund-gffunds"),
    ("博时", "fund-bosera"),
    ("南方", "fund-southern"),
    ("华夏", "fund-china"),
    ("汇添富", "fund-99fund"),
    ("嘉实", "fund-harvest"),
    ("富国", "fund-fullgoal"),
];

const SERVICES: &[(&str, &[&str])] = &[
    ("icloud", &["icloud"]),
    ("apple", &["apple", "苹果"]),
    ("netflix", &["netflix", "奈飞", "網飛"]),
    ("spotify", &["spotify"]),
    ("openai", &["openai", "chatgpt"]),
    ("claude", &["claude", "anthropic"]),
    ("youtube", &["youtube"]),
    ("adobe", &["adobe"]),
    ("microsoft", &["microsoft", "微软", "office 365", "m365"]),
    ("notion", &["notion"]),
];

/// 物品名称里认得出的品牌。
const PRODUCTS: &[(&str, &[&str])] = &[
    ("mercedes", &["奔驰", "賓士", "mercedes", "benz", "amg"]),
    (
        "apple",
        &[
            "apple", "苹果", "iphone", "ipad", "macbook", "imac", "airpods",
        ],
    ),
];

fn brand_path(name: &str, list: &[(&str, &[&str])]) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    list.iter().find_map(|(key, aliases)| {
        aliases
            .iter()
            .any(|alias| {
                if !alias.is_ascii() {
                    return name.contains(alias);
                }
                name.match_indices(alias).any(|(index, found)| {
                    let left = name[..index].chars().next_back();
                    let right = name[index + found.len()..].chars().next();
                    [left, right]
                        .into_iter()
                        .flatten()
                        .all(|c| !c.is_ascii_alphanumeric())
                })
            })
            .then(|| item_icon_path(key))
            .flatten()
    })
}

fn asset_path(class: AssetClass, code: &str, title: &str) -> Option<&'static str> {
    let prefix = match class {
        AssetClass::Cash | AssetClass::Liability => "fiat",
        AssetClass::Term => return None,
        AssetClass::Stock => "stock",
        AssetClass::Fund => "fund",
        AssetClass::Crypto => "crypto",
        AssetClass::Gold => return item_icon_path(GOLD),
    };
    item_icon_path(&format!("{prefix}-{}", code.to_ascii_lowercase())).or_else(|| {
        if class != AssetClass::Fund {
            return None;
        }
        FUND_ISSUERS
            .iter()
            .find(|(issuer, _)| title.trim_start().starts_with(issuer))
            .and_then(|(_, key)| item_icon_path(key))
    })
}

fn class_icon(class: AssetClass) -> IconName {
    match class {
        AssetClass::Cash => IconName::Wallet,
        AssetClass::Term => IconName::PiggyBank,
        AssetClass::Stock => IconName::ChartCandlestick,
        AssetClass::Fund => IconName::ChartPie,
        AssetClass::Crypto => IconName::Bitcoin,
        AssetClass::Gold => IconName::Gem,
        AssetClass::Liability => IconName::Receipt,
    }
}

fn badge(path: Option<&'static str>, icon: IconName, color: Hsla) -> Div {
    let badge = h_flex()
        .size_8()
        .flex_shrink_0()
        .justify_center()
        .rounded_full();
    // 图标已统一为四角透明的圆形，深色标志自带白底，不再另加底板。
    if let Some(path) = path {
        badge.child(img(path).size_full())
    } else {
        badge
            .bg(color.opacity(0.14))
            .child(Icon::new(icon).size(px(13.)).text_color(color))
    }
}

pub(crate) fn account_avatar(account: &Account, cx: &App) -> Div {
    let icon = match account.kind() {
        AccountKind::Bank => IconName::Landmark,
        AccountKind::MobilePayment => IconName::Wallet,
        AccountKind::ProvidentFund => IconName::PiggyBank,
        AccountKind::Exchange => IconName::ChartCandlestick,
        AccountKind::Gold => IconName::Gem,
    };
    let brand = brand_path(account.name(), INSTITUTIONS).or_else(|| {
        (account.kind() == AccountKind::Gold)
            .then(|| item_icon_path(GOLD))
            .flatten()
    });
    badge(brand, icon, cx.theme().muted_foreground)
}

pub(crate) fn asset_avatar(class: AssetClass, code: &str, title: &str, cx: &App) -> Div {
    badge(
        asset_path(class, code, title),
        class_icon(class),
        asset_class_color(class, cx),
    )
}

pub(crate) fn holding_avatar(holding: &Holding, account: Option<&Account>, cx: &App) -> Div {
    let class = AssetClass::from(holding);
    let (code, title) = match holding {
        Holding::Fiat(balance) => (balance.currency().code(), ""),
        Holding::Stock(stock) => (stock.symbol().code(), ""),
        Holding::Crypto(crypto) => (crypto.asset().code(), ""),
        Holding::Fund(fund) => (fund.code(), fund.name()),
        Holding::TermDeposit(_) | Holding::Gold(_) | Holding::GoldBar(_) => ("", ""),
    };
    let institution = match holding {
        Holding::Fiat(_) | Holding::TermDeposit(_) => {
            account.and_then(|account| brand_path(account.name(), INSTITUTIONS))
        }
        _ => None,
    };
    badge(
        institution.or_else(|| asset_path(class, code, title)),
        class_icon(class),
        asset_class_color(class, cx),
    )
}

pub(crate) fn form_avatar(kind: FormKind, cx: &App) -> Div {
    let class = match kind {
        FormKind::Fiat => AssetClass::Cash,
        FormKind::TermDeposit => AssetClass::Term,
        FormKind::Stock => AssetClass::Stock,
        FormKind::Fund => AssetClass::Fund,
        FormKind::Crypto => AssetClass::Crypto,
        FormKind::Gold | FormKind::GoldBar => AssetClass::Gold,
    };
    badge(None, class_icon(class), asset_class_color(class, cx))
}

pub(crate) fn plan_avatar(color: Hsla) -> Div {
    badge(None, IconName::PiggyBank, color)
}

pub(crate) fn product_avatar(color: Hsla) -> Div {
    badge(None, IconName::Package, color)
}

/// 物品：名称里有认得出的品牌就用品牌标志。
pub(crate) fn item_avatar(name: &str, color: Hsla) -> Div {
    badge(brand_path(name, PRODUCTS), IconName::Package, color)
}

pub(crate) fn subscription_avatar(name: &str, color: Hsla) -> Div {
    badge(brand_path(name, SERVICES), IconName::Receipt, color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AssetSource as _;
    use ledger::{Crypto, Fiat};

    #[test]
    fn supported_tokens_and_currencies_have_bundled_icons() {
        for (class, code) in Fiat::ALL
            .map(|fiat| (AssetClass::Cash, fiat.code()))
            .into_iter()
            .chain(Crypto::ALL.map(|crypto| (AssetClass::Crypto, crypto.code())))
        {
            let path = asset_path(class, code, "").expect(code);
            let png = crate::Assets.load(path).unwrap().unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "{code}");
            assert_eq!(&png[16..26], &[0, 0, 0, 96, 0, 0, 0, 96, 8, 6], "{code}");
        }
    }

    #[test]
    fn public_aliases_and_canonical_symbols_resolve_without_guessing() {
        for (label, key) in [
            ("招商银行（工资卡）", "cmb"),
            ("中国银行香港账户", "bochk"),
            ("南京银行", "njcb"),
            ("海外 OKX 账户", "okx"),
            ("富途 SG", "futu"),
            ("信银国际", "cncbi"),
            ("中信银行（国际）", "cncbi"),
            ("中信银行", "citic"),
            ("恒丰银行", "hfbank"),
            ("温州银行", "wzbank"),
            ("公积金", "gjj"),
        ] {
            assert_eq!(brand_path(label, INSTITUTIONS), item_icon_path(key));
            assert!(item_icon_path(key).is_some());
        }
        assert_eq!(brand_path("example cmbdemo", INSTITUTIONS), None);
        assert_eq!(
            brand_path("Claude Code", SERVICES),
            item_icon_path("claude")
        );
        assert_eq!(
            brand_path("奔驰 C260L", PRODUCTS),
            item_icon_path("mercedes")
        );
        assert_eq!(
            brand_path("iPhone 16 Pro", PRODUCTS),
            item_icon_path("apple")
        );
        for code in ["QQQ", "GLDM", "NVDA", "BRK-B", "0700.HK", "D05.SI", "HSBC"] {
            assert!(asset_path(AssetClass::Stock, code, "").is_some(), "{code}");
        }
        assert!(asset_path(AssetClass::Fund, "000001", "华夏成长混合").is_some());
        assert_eq!(asset_path(AssetClass::Stock, "UNKNOWN", ""), None);
        assert_eq!(asset_path(AssetClass::Gold, "", ""), item_icon_path(GOLD));
        assert!(item_icon_path(GOLD).is_some());
    }
}
