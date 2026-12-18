use gpui_kit::component::{button::Button, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
};
use rust_i18n::t;

use crate::ledger_model::DataSource;
use crate::navigation::Destination;
use crate::shell::Shell;

impl Shell {
    /// 当前目的地的内容区。尚未实现的页面显示一个明确的空状态。
    pub(crate) fn page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match self.destination {
            Destination::Overview => self.overview(cx),
            Destination::Assets => self.assets_page(cx),
            Destination::Records => self.snapshots(window, cx),
            Destination::Quotes => self.quotes_page(window, cx),
            Destination::Analysis => self.trends_page(cx),
            Destination::Savings => self.savings_page(window, cx),
            Destination::Items => self.items_page(window, cx),
            Destination::Subscriptions => self.subscriptions_page(window, cx),
            Destination::Liabilities => self.liabilities_page(window, cx),
            Destination::Gifts => self.gifts_page(window, cx),
            Destination::CashFlow => self.cash_flow_page(window, cx),
            Destination::Statement => div()
                .size_full()
                .children(self.statement_preview.clone())
                .into_any_element(),
            Destination::Settings => self.settings_page(cx),
        }
    }

    fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let model = self.ledger.read(cx);
        if model.source() != DataSource::Empty {
            return self.overview_content(cx);
        }

        h_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .gap_4()
                    .items_center()
                    .child(div().text_sm().child(t!("empty.no_ledger")))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("import")
                                    .label(t!("palette.import_backup"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_backup(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("demo")
                                    .outline()
                                    .label(t!("empty.demo"))
                                    .on_click(cx.listener(|this, _, _, cx| this.start_demo(cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}

pub(crate) fn placeholder(
    description: impl Into<SharedString>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .child(div().text_sm().child(description.into()))
        .child(
            Button::new("empty-import")
                .label(t!("palette.import_backup"))
                .on_click(cx.listener(|this, _, window, cx| this.import_backup(window, cx))),
        )
        .into_any_element()
}
