//! 状态栏的通知铃铛和浮层。

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    badge::Badge,
    button::{Button, ButtonVariants as _},
    h_flex,
    popover::Popover,
    v_flex,
};
use gpui_kit::{
    Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px,
};
use rust_i18n::t;
use tools::{Notice, NoticeKind};

use super::{Target, today};
use crate::notices_model::NoticesModel;
use crate::shell::Shell;
use crate::ui;

fn kind_icon(kind: NoticeKind) -> IconName {
    match kind {
        NoticeKind::Term => IconName::Landmark,
        NoticeKind::CardDue => IconName::CreditCard,
        NoticeKind::RentDue | NoticeKind::LeaseEnd => IconName::House,
        NoticeKind::LoanDue => IconName::Landmark,
        NoticeKind::SubRenewal | NoticeKind::SubExpiry => IconName::Repeat,
        NoticeKind::Warranty => IconName::ShieldCheck,
        NoticeKind::PlanDeadline => IconName::PiggyBank,
    }
}

fn days_text(due: NaiveDate, today: NaiveDate) -> String {
    match (due - today).num_days() {
        0 => t!("notifications.today").into_owned(),
        n if n > 0 => t!("notifications.in_days", count = n).into_owned(),
        _ => String::new(),
    }
}

/// 通知的副标题：金额 · 到期日 · 剩余天数或处理状态。
fn subtitle(notice: &Notice, today: NaiveDate, hidden: bool) -> String {
    let mut parts = Vec::new();
    if let (Some(amount), Some(currency)) = (notice.amount, notice.currency) {
        parts.push(ui::money(amount, currency, hidden));
    }
    parts.push(notice.due.format("%m-%d").to_string());
    if notice.orphaned {
        parts.push(t!("notifications.orphaned").into_owned());
    } else if notice.resolved.is_some() {
        parts.push(t!("notifications.resolved").into_owned());
    } else if notice.due >= today {
        parts.push(days_text(notice.due, today));
    }
    parts.join(" · ")
}

#[derive(Clone)]
struct Row {
    key: String,
    icon: IconName,
    title: String,
    subtitle: String,
    greyed: bool,
    target: Option<Target>,
    orphaned: bool,
}

impl Shell {
    fn set_bell_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.tools.bell_open != open {
            self.tools.bell_open = open;
            cx.notify();
        }
    }

    /// 状态栏里的铃铛：角标是未到期且未处理的条数，点击展开浮层。
    pub(crate) fn notification_bell(&self, cx: &mut Context<Self>) -> AnyElement {
        let today = today();
        let hidden = self.preferences.read(cx).amounts_hidden();
        let notices = NoticesModel::global(cx).read(cx).notices().to_vec();
        let count = tools::unresolved_count(&notices, today);

        let to_row = |notice: &Notice| Row {
            key: notice.key.clone(),
            icon: kind_icon(notice.kind),
            title: notice.title.clone(),
            subtitle: subtitle(notice, today, hidden),
            greyed: notice.greyed(today),
            target: (!notice.orphaned)
                .then(|| Target::from_source(&notice.source))
                .flatten(),
            orphaned: notice.orphaned,
        };
        let mut upcoming: Vec<&Notice> = notices.iter().filter(|n| !n.greyed(today)).collect();
        upcoming.sort_by_key(|n| n.due);
        let mut past: Vec<&Notice> = notices.iter().filter(|n| n.greyed(today)).collect();
        past.sort_by_key(|n| std::cmp::Reverse(n.due));
        let upcoming: Vec<Row> = upcoming.into_iter().map(to_row).collect();
        let past: Vec<Row> = past.into_iter().map(to_row).collect();

        let shell = cx.weak_entity();
        let change_shell = shell.clone();
        let content_shell = shell.clone();
        let trigger = Button::new("notifications")
            .ghost()
            .xsmall()
            .accessibility_label(if count > 0 {
                t!("notifications.label_count", count = count)
            } else {
                t!("notifications.title")
            })
            .child(
                Badge::new()
                    .count(count)
                    .max(99)
                    .child(Icon::new(IconName::Bell).size_4()),
            );
        Popover::new("notifications-popover")
            .anchor(Anchor::BottomRight)
            .open(self.tools.bell_open)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                change_shell
                    .update(cx, |this, cx| this.set_bell_open(open, cx))
                    .ok();
            })
            .trigger(trigger)
            .content(move |_, _, cx| {
                let muted = cx.theme().muted_foreground;
                let render_row = |row: &Row| {
                    let (shell, target) = (content_shell.clone(), row.target.clone());
                    let color = if row.greyed {
                        muted
                    } else {
                        cx.theme().foreground
                    };
                    Button::new(SharedString::from(format!("notice-{}", row.key)))
                        .ghost()
                        .w_full()
                        .h_auto()
                        .py_2()
                        .disabled(row.target.is_none())
                        .when(row.orphaned, |b| b.tooltip(t!("notifications.orphaned")))
                        .on_click(move |_, window, cx| {
                            let Some(target) = target.clone() else { return };
                            shell
                                .update(cx, |this, cx| {
                                    this.set_bell_open(false, cx);
                                    this.reveal(target, window, cx);
                                })
                                .ok();
                        })
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .items_center()
                                .text_color(color)
                                .child(Icon::new(row.icon).size_4())
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_start()
                                        .child(div().text_sm().child(row.title.clone()))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(row.subtitle.clone()),
                                        ),
                                )
                                .child(
                                    Icon::new(IconName::ChevronRight).size_4().text_color(muted),
                                ),
                        )
                };
                let group = |label: std::borrow::Cow<'static, str>, rows: &[Row]| {
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .px_2()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{label} ({})", rows.len())),
                        )
                        .children(rows.iter().map(render_row))
                };
                v_flex()
                    .id("notifications-list")
                    .test_support()
                    .w(px(344.))
                    .min_w(px(344.))
                    .max_w(px(344.))
                    .max_h(px(480.))
                    .overflow_y_scroll()
                    .gap_3()
                    .child(
                        div()
                            .px_2()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(t!("notifications.title")),
                    )
                    .when(upcoming.is_empty() && past.is_empty(), |column| {
                        column.child(
                            div()
                                .px_2()
                                .py_4()
                                .text_sm()
                                .text_color(muted)
                                .child(t!("notifications.empty")),
                        )
                    })
                    .when(!upcoming.is_empty(), |column| {
                        column.child(group(t!("notifications.upcoming"), &upcoming))
                    })
                    .when(!past.is_empty(), |column| {
                        column.child(group(t!("notifications.past"), &past))
                    })
            })
            .into_any_element()
    }
}
