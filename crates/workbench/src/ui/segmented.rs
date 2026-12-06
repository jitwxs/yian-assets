//! 分段选择：一组互斥的选项，圆角底槽里，选中的一项浮起来。

use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme as _,
    button::{Toggle as BaseToggle, ToggleGroup},
};
use gpui_kit::{
    App, ElementId, IntoElement, RenderOnce, SharedString, Styled as _, Window,
    prelude::FluentBuilder as _, px,
};

/// 分段选择里的一项。
pub(crate) struct Toggle {
    id: ElementId,
    label: Option<SharedString>,
    tooltip: Option<SharedString>,
    checked: bool,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            tooltip: None,
            checked: false,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    fn build(self, cx: &App) -> BaseToggle {
        let theme = cx.theme();
        let selected = if theme.mode.is_dark() {
            theme.accent
        } else {
            theme.secondary
        };
        let mut toggle = BaseToggle::new(self.id)
            .checked(self.checked)
            .px_3()
            .h_8()
            .rounded(px(8.))
            .text_sm();
        if let Some(label) = self.label {
            toggle = toggle.label(label);
        }
        if let Some(tooltip) = self.tooltip {
            toggle = toggle.tooltip(tooltip);
        }
        if self.checked {
            toggle
                .bg(selected)
                .text_color(theme.foreground)
                .border_1()
                .border_color(theme.border)
                .shadow_sm()
        } else {
            toggle.text_color(theme.muted_foreground)
        }
    }
}

type Change = Rc<dyn Fn(&Vec<bool>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct Segmented {
    id: ElementId,
    items: Vec<Toggle>,
    on_click: Option<Change>,
}

pub(crate) fn segmented(id: impl Into<ElementId>) -> Segmented {
    Segmented {
        id: id.into(),
        items: Vec::new(),
        on_click: None,
    }
}

impl Segmented {
    pub fn children(mut self, items: impl IntoIterator<Item = Toggle>) -> Self {
        self.items.extend(items);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&Vec<bool>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tray = cx.theme().foreground.opacity(0.06);
        let items: Vec<BaseToggle> = self.items.into_iter().map(|item| item.build(cx)).collect();
        ToggleGroup::new(self.id)
            .single()
            .gap_1()
            .p_1()
            .rounded(px(10.))
            .bg(tray)
            .children(items)
            .when_some(self.on_click, |group, handler| {
                group.on_click(move |checked, window, cx| handler(checked, window, cx))
            })
    }
}
