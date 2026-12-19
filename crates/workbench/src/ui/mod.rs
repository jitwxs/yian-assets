pub(crate) mod date;
mod dropdown;
mod item_icons;
mod segmented;
pub(crate) mod theme;

pub(crate) use dropdown::dropdown;
pub(crate) use item_icons::{
    account_avatar, asset_avatar, form_avatar, holding_avatar, item_avatar, plan_avatar,
    product_avatar, subscription_avatar,
};
pub(crate) use segmented::{Segmented, Toggle, segmented};

use rust_i18n::t;
use std::sync::{Arc, LazyLock};

use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    chart::LineChart,
    h_flex,
    popover::Popover,
    v_flex,
};
use gpui_kit::{
    App, Div, ElementId, FontFeatures, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, Window, div, prelude::FluentBuilder as _, px,
};
use ledger::Fiat;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
pub(crate) use valuation::AssetClass;

use crate::format;

/// 说明按钮：点击弹出说明文字，键盘也能打开。
#[derive(IntoElement)]
pub(crate) struct InfoTip {
    id: ElementId,
    text: SharedString,
}

pub(crate) fn info_tip(id: impl Into<ElementId>, text: impl Into<SharedString>) -> InfoTip {
    InfoTip {
        id: id.into(),
        text: text.into(),
    }
}

impl RenderOnce for InfoTip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = window.use_keyed_state(
            SharedString::from(format!("{}-open", self.id)),
            cx,
            |_, _| false,
        );
        let is_open = *open.read(cx);
        let view = window.current_view();
        let change = open.clone();
        let text = self.text;
        let content_id = SharedString::from(format!("{}-content", self.id));
        let trigger = Button::new(self.id.clone())
            .ghost()
            .xsmall()
            .icon(IconName::Info)
            .accessibility_label(t!("common.info"));
        Popover::new(SharedString::from(format!("{}-popover", self.id)))
            .open(is_open)
            .on_open_change(move |next, _, cx| {
                let next = *next;
                change.update(cx, |open, _| *open = next);
                cx.notify(view);
            })
            .trigger(trigger)
            .content(move |_, _, _| {
                div()
                    .id(content_id.clone())
                    .test_support()
                    .max_w(px(320.))
                    .p_1()
                    .text_sm()
                    .child(text.clone())
            })
    }
}

pub(crate) fn money(amount: Decimal, currency: Fiat, hidden: bool) -> String {
    if hidden {
        format::HIDDEN.to_owned()
    } else {
        format::currency_amount(amount, currency)
    }
}

pub(crate) fn change(
    delta: Decimal,
    percent: Option<Decimal>,
    currency: Fiat,
    hidden: bool,
    cx: &App,
) -> Div {
    number(change_text(delta, percent, currency, hidden)).text_color(change_color(delta, cx))
}

pub(crate) fn pnl(
    delta: Decimal,
    percent: Option<Decimal>,
    currency: Fiat,
    hidden: bool,
    cx: &App,
) -> Div {
    pnl_parts(pnl_amount(delta, currency, hidden, cx), percent, cx)
}

pub(crate) fn pnl_title(pnl: valuation::Pnl, currency: Fiat, hidden: bool, cx: &App) -> Div {
    if pnl.count == 0 {
        return title_number("—");
    }
    pnl_parts(
        pnl_amount(pnl.amount, currency, hidden, cx).text_size(px(20.)),
        pnl.percent,
        cx,
    )
}

fn pnl_amount(delta: Decimal, currency: Fiat, hidden: bool, cx: &App) -> Div {
    number(change_text(delta, None, currency, hidden)).text_color(change_color(delta, cx))
}

fn pnl_parts(amount: Div, percent: Option<Decimal>, cx: &App) -> Div {
    h_flex()
        .items_baseline()
        .gap_1p5()
        .flex_wrap()
        .child(amount)
        .when_some(percent, |row, percent| {
            row.child(
                number(format!("({})", format::percent(percent, true)))
                    .text_color(change_color(percent, cx).opacity(0.85)),
            )
        })
}

pub(crate) fn change_color(value: Decimal, cx: &App) -> Hsla {
    let (rise, fall) = format::rise_fall(cx);
    if value.is_zero() {
        cx.theme().muted_foreground
    } else if value.is_sign_negative() {
        fall
    } else {
        rise
    }
}

fn change_text(delta: Decimal, percent: Option<Decimal>, currency: Fiat, hidden: bool) -> String {
    let arrow = if delta.is_zero() {
        ""
    } else if delta.is_sign_negative() {
        "▼ "
    } else {
        "▲ "
    };
    let sign = if !hidden && !delta.is_sign_negative() {
        "+"
    } else {
        ""
    };
    let amount = money(delta, currency, hidden);
    match percent {
        Some(percent) => format!("{arrow}{sign}{amount} ({})", format::percent(percent, true)),
        None => format!("{arrow}{sign}{amount}"),
    }
}

pub(crate) fn stat(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    cx: &App,
) -> Div {
    h_flex()
        .gap_2()
        .items_baseline()
        .justify_between()
        .child(caption(label, cx))
        .child(number(value))
}

pub(crate) fn stat_grid(columns: u16, cells: impl IntoIterator<Item = Div>) -> Div {
    div()
        .grid()
        .grid_cols(columns)
        .gap_x_4()
        .gap_y_2()
        .children(cells)
}

pub(crate) fn tabular_numbers() -> FontFeatures {
    static FEATURES: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

pub(crate) fn number(value: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_right()
        .font_features(tabular_numbers())
        .child(value.into())
}

/// 首屏的大金额：40px，货币符号和小数部分小一号、浅一色。
pub(crate) fn display(value: impl Into<SharedString>, cx: &App) -> Div {
    split_amount_view(value.into(), px(40.), cx)
}

/// 卡片标题处的金额：20px，同样弱化符号和小数。
pub(crate) fn title_amount(value: impl Into<SharedString>, cx: &App) -> Div {
    split_amount_view(value.into(), px(20.), cx)
}

fn split_amount_view(text: SharedString, size: gpui_kit::Pixels, cx: &App) -> Div {
    let (prefix, whole, rest) = split_amount(&text);
    let small = size * 0.58;
    let muted = cx.theme().muted_foreground;
    h_flex()
        .items_baseline()
        .font_features(tabular_numbers())
        .when(!prefix.is_empty(), |row| {
            row.child(
                div()
                    .text_size(small)
                    .text_color(muted)
                    .mr(size * 0.06)
                    .child(prefix),
            )
        })
        .child(div().text_size(size).child(whole))
        .when(!rest.is_empty(), |row| {
            row.child(div().text_size(small).text_color(muted).child(rest))
        })
}

/// 把金额拆成「符号 / 整数 / 小数及单位」：`¥1,234.56` → (`¥`, `1,234`, `.56`)。
/// 没有数字（例如隐私模式的圆点）时整段当作整数部分。
fn split_amount(text: &str) -> (String, String, String) {
    let Some(start) = text.find(|c: char| c.is_ascii_digit()) else {
        return (String::new(), text.to_owned(), String::new());
    };
    let (prefix, body) = text.split_at(start);
    let end = body
        .find(|c: char| !(c.is_ascii_digit() || c == ','))
        .unwrap_or(body.len());
    let (whole, rest) = body.split_at(end);
    (prefix.to_owned(), whole.to_owned(), rest.to_owned())
}

pub(crate) fn caption(value: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(value.into())
}

pub(crate) fn price_text(value: Decimal) -> String {
    let places = if value.abs() >= Decimal::ONE { 2 } else { 4 };
    format::group_digits(&format!("{:.places$}", value.round_dp(places as u32)))
}

pub(crate) fn price(value: Option<Decimal>, currency: Option<Fiat>, hidden: bool) -> Div {
    number(price_label(value, currency, hidden))
}

fn price_label(value: Option<Decimal>, currency: Option<Fiat>, hidden: bool) -> String {
    if hidden {
        return format::HIDDEN.to_owned();
    }
    value.map_or("—".to_owned(), |value| {
        let price = price_text(value);
        match currency {
            Some(currency) => format!("{price} {}", currency.code()),
            None => price,
        }
    })
}

pub(crate) fn amount(value: Decimal, currency: Fiat, hidden: bool) -> Div {
    number(money(value, currency, hidden))
}

pub(crate) fn change_percent(percent: Decimal, cx: &App) -> Div {
    number(format::percent(percent, true)).text_color(change_color(percent, cx))
}

/// 列表里的涨跌幅：只给文字上色，不铺底色，一屏十几行也不吵。
pub(crate) fn change_pill(percent: Option<Decimal>, cx: &App) -> Div {
    percent
        .map_or_else(|| caption("—", cx), |p| change_percent(p, cx))
        .w(px(72.))
        .py_1()
        .text_right()
}

pub(crate) fn quantity_change(delta: Decimal, hidden: bool, cx: &App) -> Div {
    let text = if hidden {
        match delta.cmp(&Decimal::ZERO) {
            std::cmp::Ordering::Less => format!("▼ {}", format::HIDDEN),
            std::cmp::Ordering::Greater => format!("▲ {}", format::HIDDEN),
            std::cmp::Ordering::Equal => format::HIDDEN.to_owned(),
        }
    } else if delta.is_zero() {
        "—".to_owned()
    } else {
        let value = format::group_digits(&delta.normalize().to_string());
        if delta.is_sign_positive() {
            format!("+{value}")
        } else {
            value
        }
    };
    number(text).text_color(change_color(delta, cx))
}

pub(crate) fn asset_title(title: impl Into<SharedString>, subtitle: impl IntoElement) -> Div {
    v_flex()
        .min_w_0()
        .child(div().text_sm().truncate().child(title.into()))
        .child(subtitle)
}

pub(crate) fn two_line(top: impl IntoElement, bottom: impl Into<SharedString>, cx: &App) -> Div {
    two_line_elements(
        top,
        caption(bottom, cx)
            .font_features(tabular_numbers())
            .text_right(),
    )
}

pub(crate) fn two_line_elements(top: impl IntoElement, bottom: impl IntoElement) -> Div {
    v_flex().items_end().child(top).child(bottom)
}

pub(crate) fn sparkline(id: impl Into<ElementId>, closes: &[Decimal], cx: &App) -> Div {
    let frame = div().w(px(72.)).max_w_full().h_6();
    let Some((first, last)) = closes
        .first()
        .zip(closes.last())
        .filter(|_| closes.len() >= 2)
    else {
        return frame;
    };
    let data = closes
        .iter()
        .enumerate()
        .filter_map(|(index, close)| Some((index, close.to_f64()?)))
        .collect::<Vec<_>>();
    let (min, max) = data.iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(min, max), (_, close)| (min.min(*close), max.max(*close)),
    );
    let (min, max) = if min == max {
        (min - 1., max + 1.)
    } else {
        (min, max)
    };
    frame.child(
        LineChart::new(data)
            .id(id)
            .x(|(index, _)| index.to_string())
            .y(|(_, close)| *close)
            .stroke(change_color(last - first, cx))
            .linear()
            .y_domain(min, max)
            .y_padding(1., 1.)
            .x_axis(false)
            .y_axis(false)
            .grid(false)
            .interactive(false)
            .appear(false),
    )
}

pub(crate) fn hero_balance(
    id: impl Into<ElementId>,
    value: Div,
    label: impl Into<SharedString>,
    controls: Div,
    changes: Div,
) -> Div {
    v_flex()
        .gap_1()
        .child(controls)
        .child(
            value
                .id(id)
                .test_support()
                .role(gpui_kit::Role::Label)
                .aria_label(label),
        )
        .child(changes)
}

/// 面积图的填充：从线的颜色向下渐变到透明。
pub(crate) fn area_fill(color: Hsla) -> gpui_kit::Background {
    gpui_kit::linear_gradient(
        180.,
        gpui_kit::linear_color_stop(color.opacity(0.30), 0.),
        gpui_kit::linear_color_stop(color.opacity(0.), 1.),
    )
}

pub(crate) fn range_chips(
    id: impl Into<ElementId>,
    options: impl IntoIterator<Item = Toggle>,
) -> Segmented {
    segmented(id).children(options)
}

pub(crate) fn card(cx: &App) -> Div {
    v_flex()
        .w_full()
        .p_5()
        .gap_4()
        .rounded(px(12.))
        .bg(cx.theme().secondary)
}

pub(crate) fn section_header(
    label: impl Into<SharedString>,
    count: Option<usize>,
    action: Option<impl IntoElement>,
    cx: &App,
) -> Div {
    h_flex()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .child(div().text_sm().font_medium().child(label.into()))
                .when_some(count, |row, count| {
                    row.child(caption(t!("common.count_items", count = count), cx))
                }),
        )
        .when_some(action, |row, action| row.child(action))
}

pub(crate) fn asset_class_label(class: AssetClass) -> SharedString {
    match class {
        AssetClass::Cash => t!("asset_class.cash"),
        AssetClass::Term => t!("asset_class.term"),
        AssetClass::Stock => t!("asset_class.stock"),
        AssetClass::Fund => t!("asset_class.fund"),
        AssetClass::Crypto => t!("asset_class.crypto"),
        AssetClass::Gold => t!("asset_class.gold"),
        AssetClass::Liability => t!("asset_class.liability"),
    }
    .into()
}

pub(crate) fn asset_class_color(class: AssetClass, cx: &App) -> Hsla {
    let theme = cx.theme();
    match class {
        AssetClass::Cash => theme.chart_1,
        AssetClass::Term => theme.chart_2,
        AssetClass::Stock => theme.chart_3,
        AssetClass::Fund => theme.chart_4,
        AssetClass::Crypto => theme.chart_5,
        AssetClass::Gold => theme.yellow,
        AssetClass::Liability => theme.muted_foreground,
    }
}

/// Maps the pointer onto the equally spaced data points of a kit chart.
pub(crate) fn scrub_chart(
    id: impl Into<ElementId>,
    chart: impl IntoElement,
    count: usize,
    gutter: gpui_kit::Pixels,
    set_point: impl Fn(Option<usize>, &mut gpui_kit::Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::{Bounds, Pixels, StatefulInteractiveElement as _};
    use std::{cell::Cell, rc::Rc};

    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let event_bounds = bounds.clone();
    let set_point = Rc::new(set_point);
    let moved = set_point.clone();
    div()
        .on_children_prepainted(move |children, _, _| bounds.set(children.first().copied()))
        .id(id)
        .test_support()
        .w_full()
        .child(chart)
        .on_mouse_move(move |event, window, cx| {
            if let Some(bounds) = event_bounds.get()
                && count >= 2
                && bounds.size.width > gutter
            {
                let fraction = ((event.position.x - bounds.left()) / (bounds.size.width - gutter))
                    .clamp(0., 1.);
                moved(
                    Some((fraction * (count - 1) as f32).round() as usize),
                    window,
                    cx,
                );
            }
        })
        .on_hover(move |hovered, window, cx| {
            if !hovered {
                set_point(None, window, cx);
            }
        })
}

pub(crate) fn title_number(value: impl Into<SharedString>) -> Div {
    number(value).text_size(px(20.)).text_left()
}

pub(crate) const PRICE_FADE_DURATION: std::time::Duration = std::time::Duration::from_millis(150);

pub(crate) fn fade_price(value: Div, generation: Option<usize>) -> impl IntoElement {
    use gpui_kit::{Animation, AnimationExt as _};
    div().map(|container| match generation {
        Some(generation) => container.child(value.with_animation(
            ("market-price-fade", generation),
            Animation::new(PRICE_FADE_DURATION),
            |value, frame| value.opacity(0.80 + 0.20 * frame),
        )),
        None => container.child(value),
    })
}

/// 图表还在加载：一块和图表同高的骨架，中间写着在加载什么。
pub(crate) fn chart_skeleton(
    height: f32,
    label: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::AnyElement {
    div()
        .relative()
        .h(px(height))
        .w_full()
        .child(
            gpui_kit::component::skeleton::Skeleton::new()
                .size_full()
                .rounded(px(8.)),
        )
        .child(
            h_flex()
                .absolute()
                .inset_0()
                .justify_center()
                .items_center()
                .child(caption(label, cx)),
        )
        .into_any_element()
}

/// 价格变动后底色闪一下的时长。
pub(crate) const PRICE_FLASH_DURATION: std::time::Duration = std::time::Duration::from_millis(700);

/// 刷新行情后价格变了：底色按涨跌色闪一下再褪去，像行情终端那样。
/// 系统开了「减弱动态效果」时不闪。
pub(crate) fn flash_price(
    value: Div,
    flash: Option<(usize, bool)>,
    cx: &App,
) -> gpui_kit::AnyElement {
    let Some((generation, rising)) = flash.filter(|_| !cx.reduce_motion()) else {
        return value.into_any_element();
    };
    use gpui_kit::{Animation, AnimationExt as _};
    let delta = if rising { Decimal::ONE } else { -Decimal::ONE };
    let color = change_color(delta, cx);
    value
        .rounded(px(4.))
        .with_animation(
            ("market-price-flash", generation),
            Animation::new(PRICE_FLASH_DURATION),
            move |value, frame| value.bg(color.opacity(0.28 * (1. - frame))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_show_direction_and_two_decimals_while_masking_amounts() {
        assert_eq!(
            change_text(
                Decimal::new(123450, 2),
                Some(Decimal::new(126, 2)),
                Fiat::Cny,
                false
            ),
            "▲ +¥1,234.50 (+1.26%)"
        );
        assert_eq!(
            change_text(Decimal::new(-80, 0), None, Fiat::Usd, false),
            "▼ -$80.00"
        );
        assert_eq!(
            change_text(
                Decimal::new(-80, 0),
                Some(Decimal::new(-2, 0)),
                Fiat::Cny,
                true
            ),
            format!("▼ {} (-2.00%)", format::HIDDEN)
        );
        assert_eq!(
            change_text(Decimal::ZERO, Some(Decimal::ZERO), Fiat::Cny, false),
            "+¥0.00 (+0.00%)"
        );
    }

    #[test]
    fn prices_use_full_precision_below_one_and_group_large_values() {
        assert_eq!(price_text(Decimal::new(7, 3)), "0.0070");
        assert_eq!(price_text(Decimal::ONE), "1.00");
        assert_eq!(price_text(Decimal::new(123450, 2)), "1,234.50");
    }

    #[test]
    fn a_hidden_price_omits_both_the_value_and_currency() {
        let value = Some(Decimal::new(13881, 2));
        assert_eq!(price_label(value, Some(Fiat::Usd), false), "138.81 USD");
        assert_eq!(price_label(value, Some(Fiat::Usd), true), format::HIDDEN);
        assert_eq!(price_label(None, None, false), "—");
    }

    #[test]
    fn numbers_use_the_body_fonts_tabular_digits() {
        assert_eq!(
            tabular_numbers().tag_value_list(),
            &[("tnum".to_owned(), 1)]
        );
    }

    #[test]
    fn amounts_split_into_symbol_whole_and_fraction() {
        let split = |text: &str| {
            let (a, b, c) = split_amount(text);
            (a, b, c)
        };
        assert_eq!(
            split("¥1,234.56"),
            ("¥".into(), "1,234".into(), ".56".into())
        );
        assert_eq!(
            split("HK$341.00"),
            ("HK$".into(), "341".into(), ".00".into())
        );
        assert_eq!(
            split("7.1234 X"),
            (String::new(), "7".into(), ".1234 X".into())
        );
        assert_eq!(split("-$80"), ("-$".into(), "80".into(), String::new()));
        assert_eq!(
            split(format::HIDDEN),
            (String::new(), format::HIDDEN.into(), String::new())
        );
    }

    #[test]
    fn hidden_amounts_reveal_nothing() {
        assert_eq!(
            money(Decimal::new(12345, 0), Fiat::Cny, true),
            format::HIDDEN
        );
    }
}
