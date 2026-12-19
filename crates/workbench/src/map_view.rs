//! 分析 → 配置：现在的结构、相对上一期的变化、历史占比走势、账户集中度。

use rust_i18n::t;
use std::collections::BTreeMap;

use gpui_kit::component::{
    ActiveTheme as _, IconName,
    button::{Button, ButtonVariants as _},
    chart::PieChart,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px,
    relative,
};
use ledger::{Ledger, Snapshot};
use market::PriceBook;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use valuation::{AllocationDimension, AssetClass, Basis};

use crate::{format, shell::Shell, trends::AllocationView, ui};

/// 走势里最多画最近多少期。
const HISTORY: usize = 12;

/// 一个分组在最新一期的情况。
struct Group {
    label: SharedString,
    amount: Decimal,
    /// 占正资产的百分比。
    share: Decimal,
    /// 相对上一期的占比变化（百分点），没有上一期时为空。
    drift: Option<Decimal>,
    color: Hsla,
}

/// 一期快照按分组汇总的金额，只算正估值。
fn grouped(
    ledger: &Ledger,
    snapshot: &Snapshot,
    book: &PriceBook,
    currency: ledger::Fiat,
    dimension: AllocationDimension,
) -> BTreeMap<String, Decimal> {
    let values = valuation::value_snapshot(snapshot, book, currency, Basis::SnapshotDate);
    valuation::allocation_groups(ledger, snapshot, &values, dimension, |class| {
        ui::asset_class_label(class).to_string()
    })
    .into_iter()
    .map(|(label, classes)| (label, classes.values().sum()))
    .collect()
}

fn shares(amounts: &BTreeMap<String, Decimal>) -> BTreeMap<String, Decimal> {
    let total: Decimal = amounts.values().sum();
    amounts
        .iter()
        .map(|(label, amount)| {
            let share = if total > Decimal::ZERO {
                *amount / total * Decimal::ONE_HUNDRED
            } else {
                Decimal::ZERO
            };
            (label.clone(), share)
        })
        .collect()
}

fn group_color(dimension: AllocationDimension, label: &str, index: usize, cx: &App) -> Hsla {
    if dimension == AllocationDimension::Class
        && let Some(class) = [
            AssetClass::Cash,
            AssetClass::Term,
            AssetClass::Stock,
            AssetClass::Fund,
            AssetClass::Crypto,
            AssetClass::Gold,
        ]
        .into_iter()
        .find(|class| ui::asset_class_label(*class) == label)
    {
        return ui::asset_class_color(class, cx);
    }
    let theme = cx.theme();
    [
        theme.chart_1,
        theme.chart_2,
        theme.chart_3,
        theme.chart_4,
        theme.chart_5,
    ][index % 5]
}

impl Shell {
    pub(crate) fn allocation_tab(&self, cx: &Context<Self>) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        let Some(snapshot) = ledger.latest() else {
            return div().into_any_element();
        };
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let book = self.market.read(cx).book();
        let dimension = self.trends.dimension;

        let dimensions = [
            (
                AllocationDimension::Class,
                "class",
                t!("allocation.dimension.class"),
            ),
            (
                AllocationDimension::Region,
                "region",
                t!("allocation.dimension.region"),
            ),
        ];
        let view = self.trends.allocation_view;
        let views = [
            (
                AllocationView::Overview,
                "allocation-overview",
                t!("allocation.view.overview"),
            ),
            (
                AllocationView::Map,
                "allocation-map",
                t!("allocation.view.map"),
            ),
        ];
        let switches = h_flex()
            .gap_3()
            .items_center()
            .child(
                ui::segmented("allocation-dimension")
                    .children(dimensions.clone().map(|(option, key, label)| {
                        ui::Toggle::new(SharedString::from(format!("dimension-{key}")))
                            .label(label)
                            .checked(option == dimension)
                    }))
                    .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            this.trends.dimension = dimensions[index].0;
                            this.trends.map_focus = None;
                            cx.notify();
                        }
                    })),
            )
            .child(
                ui::segmented("allocation-view")
                    .children(views.clone().map(|(option, id, label)| {
                        ui::Toggle::new(id).label(label).checked(option == view)
                    }))
                    .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            this.trends.allocation_view = views[index].0;
                            this.trends.map_focus = None;
                            cx.notify();
                        }
                    })),
            )
            .child(ui::info_tip(
                "analysis-allocation-info",
                t!("allocation.info"),
            ));

        let latest = grouped(ledger, snapshot, book, currency, dimension);
        let total: Decimal = latest.values().sum();
        if latest.is_empty() || total <= Decimal::ZERO {
            return v_flex()
                .gap_3()
                .child(switches)
                .child(t!("allocation.empty"))
                .into_any_element();
        }
        let snapshots = ledger.snapshots();
        let previous = snapshots.len().checked_sub(2).map(|index| {
            shares(&grouped(
                ledger,
                &snapshots[index],
                book,
                currency,
                dimension,
            ))
        });
        let latest_shares = shares(&latest);

        let mut order: Vec<(&String, &Decimal)> = latest.iter().collect();
        order.sort_by_key(|(_, amount)| std::cmp::Reverse(**amount));
        let groups: Vec<Group> = order
            .iter()
            .enumerate()
            .map(|(index, (label, amount))| {
                let share = latest_shares[*label];
                Group {
                    label: SharedString::from((*label).clone()),
                    amount: **amount,
                    share,
                    drift: previous
                        .as_ref()
                        .map(|p| share - p.get(*label).copied().unwrap_or_default()),
                    color: group_color(dimension, label, index, cx),
                }
            })
            .collect();

        let muted = cx.theme().muted_foreground;
        let rows = v_flex()
            .id("allocation-rows")
            .test_support()
            .gap_2()
            .children(groups.iter().map(|group| {
                let (drift_text, drift_color) = match group.drift {
                    Some(drift) => (
                        format!(
                            "{}{:.1} pp",
                            if drift.is_sign_negative() { "" } else { "+" },
                            drift.round_dp(1)
                        ),
                        muted,
                    ),
                    None => ("—".to_owned(), muted),
                };
                h_flex()
                    .gap_3()
                    .items_center()
                    .text_sm()
                    .child(div().size_2p5().rounded_full().bg(group.color))
                    .child(div().w(px(72.)).child(group.label.clone()))
                    .child(
                        div().flex_1().child(
                            gpui_kit::component::progress::Progress::new(SharedString::from(
                                format!("allocation-bar-{}", group.label),
                            ))
                            .value(group.share.to_f32().unwrap_or_default())
                            .color(group.color),
                        ),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .child(ui::number(format::percent(group.share, false))),
                    )
                    .child(div().w(px(120.)).child(ui::number(ui::money(
                        group.amount,
                        currency,
                        hidden,
                    ))))
                    .child(
                        div()
                            .w(px(72.))
                            .child(ui::number(drift_text).text_color(drift_color)),
                    )
            }));

        let ring = div()
            .id("distribution-pie")
            .test_support()
            .relative()
            .w_56()
            .h_56()
            .flex_none()
            .child(
                PieChart::new(
                    groups
                        .iter()
                        .map(|g| (g.label.clone(), g.amount, g.color))
                        .collect::<Vec<_>>(),
                )
                .id("analysis-ring-chart")
                .value(|(_, amount, _)| amount.to_f32().unwrap_or_default())
                .label(|(label, _, _)| label.clone())
                .color(|(_, _, color)| *color)
                .inner_radius_ratio(0.7)
                .tooltip_name(|(label, _, _)| label.clone())
                .tooltip_value(move |(_, amount, _), _, _| {
                    let share = format::percent(*amount / total * Decimal::ONE_HUNDRED, false);
                    format!("{} · {share}", ui::money(*amount, currency, hidden)).into()
                })
                .accessibility_label(t!("allocation.donut")),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .child(ui::caption(t!("allocation.total_assets"), cx))
                    .child(ui::title_amount(ui::money(total, currency, hidden), cx)),
            );
        let current = ui::card(cx).id("allocation-current").test_support().child(
            h_flex().gap_6().items_center().child(ring).child(
                v_flex()
                    .flex_1()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .text_xs()
                            .text_color(muted)
                            .child(div().w(px(10.)))
                            .child(div().w(px(72.)).child(t!("allocation.column.group")))
                            .child(div().flex_1().child(t!("allocation.column.share")))
                            .child(div().w(px(64.)).text_right().child(""))
                            .child(
                                div()
                                    .w(px(120.))
                                    .text_right()
                                    .child(t!("allocation.column.amount")),
                            )
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .child(t!("allocation.column.change")),
                            ),
                    )
                    .child(rows),
            ),
        );

        let history = self.allocation_history(&groups, dimension, snapshots, book, currency, cx);
        let concentration = concentration_card(ledger, snapshot, book, currency, cx);

        let column = v_flex()
            .id("allocation")
            .test_support()
            .gap_4()
            .child(switches);
        match view {
            AllocationView::Overview => column.child(current).child(history).child(concentration),
            AllocationView::Map => {
                column.child(self.map_card(&groups, dimension, currency, hidden, cx))
            }
        }
        .into_any_element()
    }

    /// 最近几期各分组占比的堆叠柱：沿时间看结构。
    fn allocation_history(
        &self,
        groups: &[Group],
        dimension: AllocationDimension,
        snapshots: &[Snapshot],
        book: &PriceBook,
        currency: ledger::Fiat,
        cx: &App,
    ) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        let start = snapshots.len().saturating_sub(HISTORY);
        let columns: Vec<(String, BTreeMap<String, Decimal>)> = snapshots[start..]
            .iter()
            .map(|snapshot| {
                (
                    snapshot.date().format("%m-%d").to_string(),
                    shares(&grouped(ledger, snapshot, book, currency, dimension)),
                )
            })
            .collect();
        let muted = cx.theme().muted_foreground;
        let legend = h_flex()
            .gap_3()
            .flex_wrap()
            .children(groups.iter().map(|group| {
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .child(div().size_2().rounded_full().bg(group.color))
                    .child(group.label.clone())
            }));
        let bars = h_flex()
            .id("allocation-history-bars")
            .test_support()
            .gap_2()
            .h_32()
            .items_end()
            .children(columns.iter().map(|(_, share)| {
                v_flex()
                    .flex_1()
                    .h_full()
                    .justify_end()
                    .rounded(px(4.))
                    .overflow_hidden()
                    .children(groups.iter().rev().filter_map(|group| {
                        let value = share.get(group.label.as_ref()).copied().unwrap_or_default();
                        (value > Decimal::ZERO).then(|| {
                            div()
                                .w_full()
                                .h(relative(value.to_f32().unwrap_or_default() / 100.))
                                .bg(group.color)
                        })
                    }))
            }));
        let labels = h_flex().gap_2().children(columns.iter().map(|(label, _)| {
            div()
                .flex_1()
                .text_xs()
                .text_center()
                .text_color(muted)
                .child(label.clone())
        }));
        ui::card(cx)
            .id("allocation-history")
            .test_support()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().child(t!("allocation.history")))
                    .child(ui::caption(
                        t!("allocation.history.recent", count = columns.len()),
                        cx,
                    )),
            )
            .child(bars)
            .child(labels)
            .child(legend)
            .into_any_element()
    }
}

/// 账户集中度：最大账户、前三、等效账户数（1 / HHI）。
fn concentration_card(
    ledger: &Ledger,
    snapshot: &Snapshot,
    book: &PriceBook,
    currency: ledger::Fiat,
    cx: &App,
) -> AnyElement {
    let accounts = grouped(
        ledger,
        snapshot,
        book,
        currency,
        AllocationDimension::Account,
    );
    let mut shares: Vec<Decimal> = shares(&accounts).into_values().collect();
    shares.sort_by(|a, b| b.cmp(a));
    let top = |count: usize| -> Decimal { shares.iter().take(count).sum() };
    let hhi: Decimal = shares
        .iter()
        .map(|share| {
            let fraction = *share / Decimal::ONE_HUNDRED;
            fraction * fraction
        })
        .sum();
    let effective = if hhi > Decimal::ZERO {
        (Decimal::ONE / hhi).round_dp(1).to_string()
    } else {
        "—".to_owned()
    };
    let cell = |label: std::borrow::Cow<'static, str>, value: String| {
        v_flex()
            .gap_1()
            .child(ui::caption(label, cx))
            .child(ui::title_number(value))
    };
    ui::card(cx)
        .id("concentration")
        .test_support()
        .child(div().text_sm().child(t!("allocation.concentration")))
        .child(
            h_flex()
                .gap_8()
                .child(cell(
                    t!("allocation.concentration.top1"),
                    format::percent(top(1), false),
                ))
                .child(cell(
                    t!("allocation.concentration.top3"),
                    format::percent(top(3), false),
                ))
                .child(cell(t!("allocation.concentration.effective"), effective))
                .child(cell(
                    t!("allocation.concentration.funded"),
                    shares.len().to_string(),
                )),
        )
        .child(ui::caption(t!("allocation.concentration.info"), cx))
        .into_any_element()
}

fn legend(groups: &[Group], cx: &App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_3()
        .flex_wrap()
        .children(groups.iter().map(|group| {
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .child(div().size_2().rounded_full().bg(group.color))
                .child(group.label.clone())
                .child(
                    div()
                        .text_color(muted)
                        .child(format::percent(group.share, false)),
                )
        }))
}

/// 版图里的一块：坐标在 1000 × 400 的虚拟画布里。
struct MapTile {
    label: SharedString,
    amount: Decimal,
    color: Hsla,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// 点开后要拆的账户；不能再拆的为空。
    drill: Option<String>,
}

const CANVAS: (f64, f64) = (1000., 400.);

/// 一个正估值持仓。
struct Held {
    account: String,
    name: String,
    class: AssetClass,
    amount: Decimal,
}

impl Shell {
    /// 版图只有一层：分组（颜色）里直接铺账户；账户有多个持仓时点开，改铺它的持仓。
    fn map_card(
        &self,
        groups: &[Group],
        dimension: AllocationDimension,
        currency: ledger::Fiat,
        hidden: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        let Some(snapshot) = ledger.latest() else {
            return div().into_any_element();
        };
        let book = self.market.read(cx).book();
        let values = valuation::value_snapshot(snapshot, book, currency, Basis::SnapshotDate);
        let held: Vec<Held> = snapshot
            .positions()
            .iter()
            .zip(values.positions())
            .filter_map(|(position, valued)| {
                let amount = valued.value().filter(|v| *v > Decimal::ZERO)?;
                Some(Held {
                    account: position.account().to_owned(),
                    name: valued.label().to_owned(),
                    class: AssetClass::from(position.holding()),
                    amount,
                })
            })
            .collect();
        let group_of = |item: &Held| -> String {
            match dimension {
                AllocationDimension::Region => ledger
                    .account(&item.account)
                    .map_or(t!("region.unclassified"), |account| {
                        account.region().label()
                    })
                    .into_owned(),
                _ => ui::asset_class_label(item.class).to_string(),
            }
        };
        let color_of = |label: &str| {
            groups
                .iter()
                .find(|group| group.label.as_ref() == label)
                .map_or(cx.theme().muted_foreground, |group| group.color)
        };
        let count_in = |account: &str| held.iter().filter(|item| item.account == account).count();

        let focus = self
            .trends
            .map_focus
            .clone()
            .filter(|account| count_in(account) > 1);
        let mut tiles: Vec<MapTile> = Vec::new();
        let mut outlines: Vec<(f64, f64, f64, f64, Hsla)> = Vec::new();
        let header;
        if let Some(account) = &focus {
            // 第二步：一个账户的持仓。
            let mut items: Vec<(String, Decimal, Hsla)> = held
                .iter()
                .filter(|item| item.account == *account)
                .map(|item| {
                    let color = match dimension {
                        AllocationDimension::Region => color_of(&group_of(item)),
                        _ => ui::asset_class_color(item.class, cx),
                    };
                    (item.name.clone(), item.amount, color)
                })
                .collect();
            items.sort_by_key(|(_, amount, _)| std::cmp::Reverse(*amount));
            let points: Vec<_> = items
                .iter()
                .map(|(label, amount, _)| (label.clone(), amount.to_f64().unwrap_or_default()))
                .collect();
            for tile in valuation::treemap(&points, CANVAS.0, CANVAS.1) {
                let Some((label, amount, color)) =
                    items.iter().find(|(label, _, _)| *label == tile.label)
                else {
                    continue;
                };
                tiles.push(MapTile {
                    label: SharedString::from(label.clone()),
                    amount: *amount,
                    color: *color,
                    x: tile.x,
                    y: tile.y,
                    w: tile.w,
                    h: tile.h,
                    drill: None,
                });
            }
            let total: Decimal = items.iter().map(|(_, amount, _)| *amount).sum();
            header = h_flex()
                .gap_3()
                .items_center()
                .child(
                    Button::new("map-back")
                        .ghost()
                        .h_8()
                        .px_3()
                        .rounded_lg()
                        .icon(IconName::ArrowLeft)
                        .label(t!("common.back"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.trends.map_focus = None;
                            cx.notify();
                        })),
                )
                .child(div().text_sm().child(t!(
                    "allocation.map.account",
                    account = account,
                    amount = ui::money(total, currency, hidden)
                )))
                .into_any_element();
        } else {
            // 第一步：分组的块里直接铺账户。
            let group_points: Vec<_> = groups
                .iter()
                .map(|group| {
                    (
                        group.label.to_string(),
                        group.amount.to_f64().unwrap_or_default(),
                    )
                })
                .collect();
            for block in valuation::treemap(&group_points, CANVAS.0, CANVAS.1) {
                let color = color_of(&block.label);
                outlines.push((block.x, block.y, block.w, block.h, color));
                let mut accounts: BTreeMap<String, Decimal> = BTreeMap::new();
                for item in held.iter().filter(|item| group_of(item) == block.label) {
                    *accounts.entry(item.account.clone()).or_default() += item.amount;
                }
                let points: Vec<_> = accounts
                    .iter()
                    .map(|(account, amount)| (account.clone(), amount.to_f64().unwrap_or_default()))
                    .collect();
                for tile in valuation::treemap(&points, block.w, block.h) {
                    let amount = accounts.get(&tile.label).copied().unwrap_or_default();
                    tiles.push(MapTile {
                        drill: (count_in(&tile.label) > 1).then(|| tile.label.clone()),
                        label: SharedString::from(tile.label),
                        amount,
                        color,
                        x: block.x + tile.x,
                        y: block.y + tile.y,
                        w: tile.w,
                        h: tile.h,
                    });
                }
            }
            header = ui::caption(t!("allocation.map.hint"), cx).into_any_element();
        }
        let total: Decimal = tiles.iter().map(|tile| tile.amount).sum();
        let border = cx.theme().background;
        let canvas = div()
            .id("landscape")
            .test_support()
            .relative()
            .w_full()
            .h_80()
            .children(outlines.iter().map(|(x, y, w, h, color)| {
                div()
                    .absolute()
                    .left(relative((*x / CANVAS.0) as f32))
                    .top(relative((*y / CANVAS.1) as f32))
                    .w(relative((*w / CANVAS.0) as f32))
                    .h(relative((*h / CANVAS.1) as f32))
                    .when(*w > 12. && *h > 12., |element| {
                        element.border_2().border_color(color.opacity(0.9))
                    })
            }))
            .children(tiles.into_iter().map(|tile| {
                let color = tile.color;
                let drill = tile.drill.clone();
                div()
                    .id(SharedString::from(format!("map-tile-{}", tile.label)))
                    .test_support()
                    .absolute()
                    .left(relative((tile.x / CANVAS.0) as f32))
                    .top(relative((tile.y / CANVAS.1) as f32))
                    .w(relative((tile.w / CANVAS.0) as f32))
                    .h(relative((tile.h / CANVAS.1) as f32))
                    .bg(color.opacity(0.45))
                    .overflow_hidden()
                    .text_sm()
                    // 内边距和边框会撑大盒子，小块不留，否则会压到邻居。
                    .when(tile.w > 8. && tile.h > 8., |element| {
                        element.border_1().border_color(border)
                    })
                    .when(tile.w > 110. && tile.h > 70., |element| element.p_2())
                    .when(
                        (tile.w > 40. && tile.h > 30.) && !(tile.w > 110. && tile.h > 70.),
                        |element| element.p_0p5(),
                    )
                    .when_some(drill, |element, account| {
                        element
                            .cursor_pointer()
                            .hover(|element| element.bg(color.opacity(0.65)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.trends.map_focus = Some(account.clone());
                                cx.notify();
                            }))
                    })
                    .child(div().truncate().child(tile.label.clone()))
                    .child(div().text_xs().child(format::percent(
                        tile.amount / total.max(Decimal::ONE) * Decimal::ONE_HUNDRED,
                        false,
                    )))
                    .child(div().text_xs().truncate().child(ui::money(
                        tile.amount,
                        currency,
                        hidden,
                    )))
            }));
        ui::card(cx)
            .child(header)
            .child(canvas)
            .child(legend(groups, cx))
            .into_any_element()
    }
}
