//! 导出收益分享海报：当前趋势页所选区间，保存为 PNG。隐私模式下不画金额。

use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{AppContext as _, Context, Window};
use rust_decimal::prelude::ToPrimitive as _;
use rust_i18n::t;

use crate::data_flow::{dirs_home, file_name, show_problem};
use crate::format;
use crate::shell::Shell;
use crate::ui;

impl Shell {
    /// 按当前区间生成海报。记录不足两期时返回原因。
    pub fn build_poster(&self, cx: &Context<Self>) -> Result<poster::Poster, String> {
        let ledger = self.ledger.read(cx).ledger();
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let book = self.market.read(cx).book();
        let points = self
            .trends
            .range
            .select(&valuation::history(ledger, book, currency));
        if points.len() < 2 {
            return Err(t!("poster.too_few").to_string());
        }
        let (first, last) = (&points[0], &points[points.len() - 1]);
        let gold_percent = valuation::gold_cny_per_gram(book, first.date)
            .zip(valuation::gold_cny_per_gram(book, last.date))
            .filter(|(start, _)| start.is_sign_positive() && !start.is_zero())
            .and_then(|(start, end)| {
                ((end - start) / start * rust_decimal::Decimal::ONE_HUNDRED).to_f64()
            });
        let (rise, fall) = format::rise_fall(cx);
        let hex = |color: gpui_kit::Hsla| {
            let rgba = gpui_kit::Rgba::from(color);
            format!(
                "#{:02x}{:02x}{:02x}",
                (rgba.r * 255.0).round() as u8,
                (rgba.g * 255.0).round() as u8,
                (rgba.b * 255.0).round() as u8
            )
        };
        Ok(poster::Poster {
            period: t!("common.date_range", from = first.date, to = last.date).to_string(),
            series: points
                .iter()
                .map(|p| p.net_worth.to_f64().unwrap_or_default())
                .collect(),
            gold_percent,
            amounts: (!hidden).then(|| {
                (
                    ui::money(first.net_worth, currency, false),
                    ui::money(last.net_worth, currency, false),
                )
            }),
            rise_color: hex(rise),
            fall_color: hex(fall),
        })
    }

    pub fn export_poster(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let poster = match self.build_poster(cx) {
            Ok(poster) => poster,
            Err(reason) => {
                return show_problem(window, cx, t!("poster.render_failed").to_string(), reason);
            }
        };
        let directory = dirs_home().unwrap_or_else(|| std::path::Path::new(".").to_owned());
        let suggested = format!("yian-poster-{}.png", chrono::Local::now().format("%Y%m%d"));
        let chosen = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let rendered = cx
                .background_spawn(async move { poster.png() })
                .await
                .and_then(|bytes| {
                    std::fs::write(&path, bytes)
                        .map(|()| path)
                        .map_err(|e| e.to_string())
                });
            this.update_in(cx, |_, window, cx| match rendered {
                Ok(path) => window.push_notification(
                    Notification::success(t!("poster.saved", file = file_name(&path))),
                    cx,
                ),
                Err(reason) => {
                    show_problem(window, cx, t!("poster.export_failed").to_string(), reason)
                }
            })
            .ok();
        })
        .detach();
    }
}
