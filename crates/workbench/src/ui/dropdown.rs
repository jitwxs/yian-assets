//! 下拉选择：按钮显示当前选项，点开列出全部选项，选中项打勾。
//!
//! 币种这类选项会越来越多，排成一排按钮放不下，统一用它。

use std::rc::Rc;

use gpui_kit::component::{
    button::Button,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::{App, ElementId, IntoElement, SharedString, Styled as _, Window, px};

/// 菜单最高多少，超出后滚动。
const MAX_MENU_HEIGHT: f32 = 320.;

pub(crate) fn dropdown(
    id: impl Into<ElementId>,
    options: Vec<SharedString>,
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = options.get(selected).cloned().unwrap_or_default();
    let options = Rc::new(options);
    let on_select = Rc::new(on_select);
    Button::new(id)
        .outline()
        .h_8()
        .px_3()
        .rounded_lg()
        .min_w(px(96.))
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            let menu = menu.max_h(px(MAX_MENU_HEIGHT)).scrollable(true);
            options
                .iter()
                .enumerate()
                .fold(menu, |menu, (index, option)| {
                    let on_select = on_select.clone();
                    menu.item(
                        PopupMenuItem::new(option.clone())
                            .checked(index == selected)
                            .on_click(move |_, window, cx| on_select(index, window, cx)),
                    )
                })
        })
}
