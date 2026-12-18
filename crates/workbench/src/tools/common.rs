//! 四个工具页共用的部件：表单（抽屉或对话框）、删除确认、空状态、行尾菜单、取值与解析。

use rust_i18n::t;
use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    date_picker::{DatePicker, DatePickerEvent, DatePickerState},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    notification::Notification,
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window, div, prelude::FluentBuilder as _, px,
};
use rust_decimal::Decimal;

// ---------------------------------------------------------------- 表单

pub(crate) enum Control {
    /// 文本、数字、日期都用文本框。
    Text(Entity<InputState>),
    /// 单选。
    Choice {
        options: Vec<String>,
        selected: usize,
    },
    /// 下拉单选，选项多或会增加时用（如币种）。
    Select {
        options: Vec<String>,
        selected: usize,
    },
    Switch(bool),
    /// 日期控件，可清空。
    Date(Entity<DatePickerState>),
    /// 多选。
    Multi {
        options: Vec<String>,
        on: Vec<bool>,
    },
    /// 文本框，下面列出匹配的已有选项，点一下填入。
    Suggest {
        input: Entity<InputState>,
        options: Vec<String>,
    },
}

/// 按表单当前内容决定字段是否显示。
pub(crate) type ShowWhen = Rc<dyn Fn(&Form, &App) -> bool>;

/// 建议列表最多列几项。
const MAX_SUGGESTIONS: usize = 8;

pub(crate) struct Field {
    pub key: &'static str,
    pub label: SharedString,
    pub control: Control,
    /// 只在另一个单选字段选中某一项时显示。
    pub show_if: Option<(&'static str, usize)>,
    /// 只在条件成立时显示。
    pub show_when: Option<ShowWhen>,
    /// 两个相邻的 `half` 字段并排。
    pub half: bool,
    pub hint: Option<String>,
}

impl Field {
    fn new(key: &'static str, label: impl Into<SharedString>, control: Control) -> Self {
        Self {
            key,
            label: label.into(),
            control,
            show_if: None,
            show_when: None,
            half: false,
            hint: None,
        }
    }

    pub fn text(
        window: &mut Window,
        cx: &mut App,
        key: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<String>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        let value = value.into();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(placeholder)
        });
        Self::new(key, label, Control::Text(input))
    }

    /// 金额：隐私模式下文本框遮挡。
    pub fn money(
        window: &mut Window,
        cx: &mut App,
        key: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<String>,
        hidden: bool,
    ) -> Self {
        let value = value.into();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .masked(hidden)
        });
        Self::new(key, label, Control::Text(input))
    }

    /// 日期：`value` 为 `YYYY-MM-DD`，空串表示没有选。
    pub fn date(
        window: &mut Window,
        cx: &mut App,
        key: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<String>,
    ) -> Self {
        let parsed = NaiveDate::parse_from_str(value.into().trim(), "%Y-%m-%d").ok();
        let state = crate::ui::date::date_state(window, cx, parsed);
        Self::new(key, label, Control::Date(state))
    }

    pub fn choice(
        key: &'static str,
        label: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<String>>,
        selected: usize,
    ) -> Self {
        Self::new(
            key,
            label,
            Control::Choice {
                options: options.into_iter().map(Into::into).collect(),
                selected,
            },
        )
    }

    /// 文本框加建议：`options` 按优先顺序给出，输入时只列出包含所输文字的项。
    pub fn suggest(
        window: &mut Window,
        cx: &mut App,
        key: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<String>,
        placeholder: impl Into<SharedString>,
        options: Vec<String>,
    ) -> Self {
        let value = value.into();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(placeholder)
        });
        Self::new(key, label, Control::Suggest { input, options })
    }

    pub fn select(
        key: &'static str,
        label: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<String>>,
        selected: usize,
    ) -> Self {
        Self::new(
            key,
            label,
            Control::Select {
                options: options.into_iter().map(Into::into).collect(),
                selected,
            },
        )
    }

    pub fn switch(key: &'static str, label: impl Into<SharedString>, on: bool) -> Self {
        Self::new(key, label, Control::Switch(on))
    }

    pub fn multi(
        key: &'static str,
        label: impl Into<SharedString>,
        options: Vec<String>,
        on: Vec<bool>,
    ) -> Self {
        Self::new(key, label, Control::Multi { options, on })
    }

    pub fn half(mut self) -> Self {
        self.half = true;
        self
    }

    pub fn show_if(mut self, key: &'static str, value: usize) -> Self {
        self.show_if = Some((key, value));
        self
    }

    pub fn show_when(mut self, show: impl Fn(&Form, &App) -> bool + 'static) -> Self {
        self.show_when = Some(Rc::new(show));
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

pub(crate) struct Form {
    pub fields: Vec<Field>,
}

impl Form {
    pub fn new(fields: Vec<Field>) -> Self {
        Self { fields }
    }

    fn field(&self, key: &str) -> &Field {
        self.fields
            .iter()
            .find(|field| field.key == key)
            .unwrap_or_else(|| panic!("the form has no field {key}"))
    }

    /// 文本框里去掉首尾空白的内容。
    pub fn text(&self, key: &str, cx: &App) -> String {
        match &self.field(key).control {
            Control::Text(input) | Control::Suggest { input, .. } => {
                input.read(cx).value().trim().to_owned()
            }
            Control::Date(state) => crate::ui::date::picked_date(state.read(cx))
                .map(|date| date.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn choice(&self, key: &str) -> usize {
        match &self.field(key).control {
            Control::Choice { selected, .. } | Control::Select { selected, .. } => *selected,
            _ => 0,
        }
    }

    pub fn on(&self, key: &str) -> bool {
        matches!(self.field(key).control, Control::Switch(true))
    }

    /// 多选里选中的下标。
    pub fn picked(&self, key: &str) -> Vec<usize> {
        match &self.field(key).control {
            Control::Multi { on, .. } => on
                .iter()
                .enumerate()
                .filter_map(|(index, on)| on.then_some(index))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// 字段此刻是否显示。
    pub fn visible(&self, field: &Field, cx: &App) -> bool {
        field
            .show_if
            .is_none_or(|(key, value)| self.choice(key) == value)
            && field.show_when.as_ref().is_none_or(|show| show(self, cx))
    }
}

pub(crate) type Submit = Rc<dyn Fn(&Form, &mut Window, &mut App) -> Result<(), String>>;
pub(crate) type Preview = Rc<dyn Fn(&Form, &App) -> Option<String>>;

pub(crate) struct FormSpec {
    pub id: &'static str,
    pub title: String,
    pub submit_label: SharedString,
    pub form: Form,
    pub submit: Submit,
    pub preview: Option<Preview>,
    /// 小表单用对话框，其余用右侧抽屉。
    pub dialog: bool,
}

pub(crate) struct FormView {
    id: &'static str,
    submit_label: SharedString,
    form: Form,
    error: Option<String>,
    submit: Submit,
    preview: Option<Preview>,
    dialog: bool,
    /// 抽屉底部的第二个提交按钮（如「保存并再记一笔」），只在抽屉里显示。
    again: Option<(SharedString, Submit)>,
    _subscriptions: Vec<Subscription>,
}

impl FormView {
    fn new(spec: FormSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inputs: Vec<Entity<InputState>> = spec
            .form
            .fields
            .iter()
            .filter_map(|field| match &field.control {
                Control::Text(input) | Control::Suggest { input, .. } => Some(input.clone()),
                _ => None,
            })
            .collect();
        let dates: Vec<Entity<DatePickerState>> = spec
            .form
            .fields
            .iter()
            .filter_map(|field| match &field.control {
                Control::Date(state) => Some(state.clone()),
                _ => None,
            })
            .collect();
        let date_subscriptions: Vec<Subscription> = dates
            .iter()
            .map(|state| cx.subscribe(state, |_, _, _: &DatePickerEvent, cx| cx.notify()))
            .collect();
        // 回车保存。
        let mut subscriptions: Vec<Subscription> =
            inputs
                .iter()
                .map(|input| {
                    cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::PressEnter { .. } => this.save(window, cx),
                            InputEvent::Change => cx.notify(),
                            _ => {}
                        }
                    })
                })
                .collect();
        subscriptions.extend(date_subscriptions);
        Self {
            id: spec.id,
            submit_label: spec.submit_label,
            form: spec.form,
            error: None,
            submit: spec.submit,
            preview: spec.preview,
            dialog: spec.dialog,
            again: None,
            _subscriptions: subscriptions,
        }
    }

    fn close(&self, window: &mut Window, cx: &mut App) {
        if self.dialog {
            window.close_dialog(cx);
        } else {
            window.close_sheet(cx);
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let submit = self.submit.clone();
        self.run(submit, window, cx);
    }

    fn save_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, submit)) = self.again.clone() {
            self.run(submit, window, cx);
        }
    }

    fn run(&mut self, submit: Submit, window: &mut Window, cx: &mut Context<Self>) {
        match submit(&self.form, window, cx) {
            Ok(()) => self.close(window, cx),
            Err(reason) => {
                self.error = Some(reason);
                cx.notify();
            }
        }
    }

    fn field_id(&self, key: &str) -> SharedString {
        SharedString::from(format!("{}-{key}", self.id))
    }

    fn render_field(&self, field: &Field, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let key = field.key;
        let id = self.field_id(key);
        let control: AnyElement = match &field.control {
            Control::Text(input) => div()
                .id(id.clone())
                .test_support()
                .child(Input::new(input))
                .into_any_element(),
            Control::Choice { options, selected } => h_flex()
                .id(id.clone())
                .test_support()
                .flex_wrap()
                .gap_1()
                .children(options.iter().enumerate().map(|(index, label)| {
                    let chip = Button::new(SharedString::from(format!("{id}-{index}")))
                        .h_8()
                        .px_3()
                        .rounded_lg()
                        .label(label.clone());
                    let chip = if index == *selected {
                        chip.primary()
                    } else {
                        chip.outline()
                    };
                    chip.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(field) = this.form.fields.iter_mut().find(|f| f.key == key)
                            && let Control::Choice { selected, .. } = &mut field.control
                        {
                            *selected = index;
                        }
                        this.error = None;
                        cx.notify();
                    }))
                }))
                .into_any_element(),
            Control::Suggest { input, options } => {
                let typed = input.read(cx).value().trim().to_lowercase();
                let matches: Vec<String> = options
                    .iter()
                    .filter(|option| {
                        let lower = option.to_lowercase();
                        lower != typed && (typed.is_empty() || lower.contains(&typed))
                    })
                    .take(MAX_SUGGESTIONS)
                    .cloned()
                    .collect();
                v_flex()
                    .gap_2()
                    .child(div().id(id.clone()).test_support().child(Input::new(input)))
                    .when(!matches.is_empty(), |column| {
                        column.child(h_flex().flex_wrap().gap_1().children(
                            matches.into_iter().enumerate().map(|(index, option)| {
                                let input = input.clone();
                                Button::new(SharedString::from(format!("{id}-pick-{index}")))
                                    .ghost()
                                    .small()
                                    .label(option.clone())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let option = option.clone();
                                        input.update(cx, |state, cx| {
                                            state.set_value(option, window, cx)
                                        });
                                        this.error = None;
                                        cx.notify();
                                    }))
                            }),
                        ))
                    })
                    .into_any_element()
            }
            Control::Select { options, selected } => {
                let view = cx.entity().downgrade();
                h_flex()
                    .child(crate::ui::dropdown(
                        id.clone(),
                        options.iter().cloned().map(SharedString::from).collect(),
                        *selected,
                        move |index, _, cx| {
                            view.update(cx, |this, cx| {
                                if let Some(field) =
                                    this.form.fields.iter_mut().find(|f| f.key == key)
                                    && let Control::Select { selected, .. } = &mut field.control
                                {
                                    *selected = index;
                                }
                                this.error = None;
                                cx.notify();
                            })
                            .ok();
                        },
                    ))
                    .into_any_element()
            }
            Control::Date(state) => div()
                .id(id.clone())
                .test_support()
                .child(
                    DatePicker::new(state)
                        .cleanable(true)
                        .placeholder(t!("common.pick_date")),
                )
                .into_any_element(),
            Control::Switch(on) => Switch::new(id.clone())
                .checked(*on)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    if let Some(field) = this.form.fields.iter_mut().find(|f| f.key == key)
                        && let Control::Switch(on) = &mut field.control
                    {
                        *on = *checked;
                    }
                    cx.notify();
                }))
                .into_any_element(),
            Control::Multi { options, on } => h_flex()
                .id(id.clone())
                .test_support()
                .flex_wrap()
                .gap_1()
                .children(
                    options
                        .iter()
                        .zip(on)
                        .enumerate()
                        .map(|(index, (label, on))| {
                            let chip = Button::new(SharedString::from(format!("{id}-{index}")))
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .label(label.clone());
                            let chip = if *on { chip.primary() } else { chip.outline() };
                            chip.on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(field) =
                                    this.form.fields.iter_mut().find(|f| f.key == key)
                                    && let Control::Multi { on, .. } = &mut field.control
                                {
                                    on[index] = !on[index];
                                }
                                cx.notify();
                            }))
                        }),
                )
                .into_any_element(),
        };
        v_flex()
            .gap_1()
            .when(field.half, |column| column.flex_1().min_w_0())
            .child(div().text_xs().text_color(muted).child(field.label.clone()))
            .child(control)
            .when_some(field.hint.clone(), |column, hint| {
                column.child(div().text_xs().text_color(muted).child(hint))
            })
            .into_any_element()
    }
}

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let visible: Vec<&Field> = self
            .form
            .fields
            .iter()
            .filter(|field| self.form.visible(field, cx))
            .collect();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        while index < visible.len() {
            let field = visible[index];
            if field.half && visible.get(index + 1).is_some_and(|next| next.half) {
                rows.push(
                    h_flex()
                        .gap_3()
                        .items_start()
                        .child(self.render_field(field, cx))
                        .child(self.render_field(visible[index + 1], cx))
                        .into_any_element(),
                );
                index += 2;
            } else {
                rows.push(self.render_field(field, cx));
                index += 1;
            }
        }
        let preview = self
            .preview
            .as_ref()
            .and_then(|preview| preview(&self.form, cx));
        let id = self.id;
        v_flex()
            .id(SharedString::from(format!("{id}-form")))
            .test_support()
            .gap_3()
            .children(rows)
            .when_some(preview, |column, text| {
                column.child(
                    div()
                        .id(SharedString::from(format!("{id}-preview")))
                        .test_support()
                        .text_xs()
                        .text_color(muted)
                        .child(text),
                )
            })
            .when(self.dialog, |column| {
                column.children(self.error_line(cx)).child(buttons(
                    self.id,
                    self.submit_label.clone(),
                    cx,
                ))
            })
    }
}

impl FormView {
    fn error_line(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let id = self.id;
        self.error.clone().map(|error| {
            div()
                .id(SharedString::from(format!("{id}-error")))
                .test_support()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(error)
                .into_any_element()
        })
    }
}

fn buttons(id: &'static str, label: SharedString, cx: &mut Context<FormView>) -> impl IntoElement {
    h_flex()
        .justify_end()
        .gap_2()
        .pt_2()
        .child(
            Button::new(SharedString::from(format!("{id}-cancel")))
                .outline()
                .label(t!("common.cancel"))
                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
        )
        .child(
            Button::new(SharedString::from(format!("{id}-save")))
                .primary()
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
        )
}

/// 抽屉底部固定的「取消 / 保存」，表单太长时也始终看得到。
struct FormFooter {
    form: Entity<FormView>,
    _observe: Subscription,
}

impl Render for FormFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = self.form.clone();
        let (id, label, error, again) = {
            let view = form.read(cx);
            (
                view.id,
                view.submit_label.clone(),
                view.error.clone(),
                view.again.as_ref().map(|(label, _)| label.clone()),
            )
        };
        let danger = cx.theme().danger;
        let (cancel, repeat, save) = (form.clone(), form.clone(), form);
        v_flex()
            .w_full()
            .gap_2()
            .when_some(error, |column, error| {
                column.child(
                    div()
                        .id(SharedString::from(format!("{id}-error")))
                        .test_support()
                        .text_sm()
                        .text_color(danger)
                        .child(error),
                )
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new(SharedString::from(format!("{id}-cancel")))
                            .outline()
                            .label(t!("common.cancel"))
                            .on_click(move |_, window, cx| {
                                cancel.update(cx, |form, cx| form.close(window, cx))
                            }),
                    )
                    .when_some(again, |row, label| {
                        row.child(
                            Button::new(SharedString::from(format!("{id}-again")))
                                .outline()
                                .label(label)
                                .on_click(move |_, window, cx| {
                                    repeat.update(cx, |form, cx| form.save_again(window, cx))
                                }),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("{id}-save")))
                            .primary()
                            .label(label)
                            .on_click(move |_, window, cx| {
                                save.update(cx, |form, cx| form.save(window, cx))
                            }),
                    ),
            )
    }
}

/// 打开表单。同一时间只有一个抽屉或对话框。
pub(crate) fn open_form(spec: FormSpec, window: &mut Window, cx: &mut App) {
    open_form_with(spec, None, window, cx);
}

/// 打开表单，抽屉底部多一个提交按钮 `again`。
pub(crate) fn open_form_with(
    spec: FormSpec,
    again: Option<(SharedString, Submit)>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_sheet(cx) || window.has_active_dialog(cx) {
        return;
    }
    let title = SharedString::from(spec.title.clone());
    let dialog = spec.dialog;
    let first = spec
        .form
        .fields
        .iter()
        .find_map(|field| match &field.control {
            Control::Text(input) | Control::Suggest { input, .. } => Some(input.clone()),
            _ => None,
        });
    let view = cx.new(|cx| {
        let mut view = FormView::new(spec, window, cx);
        view.again = again;
        view
    });
    if dialog {
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title(title.clone()).w(px(420.)).child(view.clone())
        });
    } else {
        let footer = cx.new(|cx| FormFooter {
            _observe: cx.observe(&view, |_, _, cx| cx.notify()),
            form: view.clone(),
        });
        window.open_sheet(cx, move |sheet, _, _| {
            sheet
                .title(title.clone())
                .size(px(420.))
                .child(view.clone())
                .footer(footer.clone())
        });
    }
    if let Some(input) = first {
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }
}

/// 删除确认：标题写清对象。
pub(crate) fn confirm_delete(
    title: String,
    description: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    delete: impl Fn(&mut Window, &mut App) + 'static,
) {
    let delete = Rc::new(delete);
    let description = description.into();
    window.open_alert_dialog(cx, move |alert, _, _| {
        let delete = delete.clone();
        alert
            .title(title.clone())
            .description(description.clone())
            .ok_text(t!("common.delete"))
            .ok_variant(ButtonVariant::Danger)
            .cancel_text(t!("common.cancel"))
            .show_cancel(true)
            .on_ok(move |_, window, cx| {
                delete(window, cx);
                true
            })
    });
}

/// 操作失败时的提示。
pub(crate) fn report(result: Result<(), String>, window: &mut Window, cx: &mut App) {
    if let Err(reason) = result {
        window.push_notification(Notification::error(reason), cx);
    }
}

// ---------------------------------------------------------------- 页面部件

/// 页头：标题（可带一行说明）和右侧主操作。
pub(crate) fn page_header(
    title: impl Into<SharedString>,
    subtitle: Option<String>,
    actions: impl IntoElement,
    cx: &App,
) -> gpui_kit::Div {
    h_flex()
        .items_end()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xl()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(title.into()),
                )
                .when_some(subtitle, |column, text| {
                    column.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(text),
                    )
                }),
        )
        .child(actions)
}

/// 空状态：一句标题、一句用途、一个主按钮。
pub(crate) fn empty_state(
    id: &'static str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    button: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .test_support()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .py_16()
        .child(
            div()
                .text_base()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(title.into()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(description.into()),
        )
        .child(
            Button::new(SharedString::from(format!("{id}-add")))
                .primary()
                .icon(IconName::Plus)
                .label(button.into())
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
        .into_any_element()
}

/// 没有按钮的空状态：新建入口在页头。
pub(crate) fn empty_note(
    id: &'static str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .test_support()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .py_16()
        .child(
            div()
                .text_base()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(title.into()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(description.into()),
        )
        .into_any_element()
}

/// `(读不懂的条目数, 归档保留的旧条目数)`。
pub(crate) fn unreadable_notice(
    (unreadable, archived): (usize, usize),
    cx: &App,
) -> Option<AnyElement> {
    let mut parts = Vec::new();
    if unreadable > 0 {
        parts.push(t!("tools.unreadable", count = unreadable).into_owned());
    }
    if archived > 0 {
        parts.push(t!("tools.archived", count = archived).into_owned());
    }
    (!parts.is_empty()).then(|| {
        div()
            .id("tools-unreadable")
            .test_support()
            .text_sm()
            .text_color(cx.theme().danger)
            .child(parts.join(" "))
            .into_any_element()
    })
}

/// 行尾 `⋯` 菜单的一项。
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct MenuAction {
    pub label: SharedString,
    pub danger: bool,
    pub disabled: bool,
    pub run: Action,
}

impl MenuAction {
    pub fn new(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            danger: false,
            disabled: false,
            run: Rc::new(run),
        }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

fn build_menu(menu: PopupMenu, actions: &[MenuAction]) -> PopupMenu {
    let mut menu = menu;
    for action in actions {
        let run = action.run.clone();
        let item = PopupMenuItem::new(action.label.clone())
            .disabled(action.disabled)
            .on_click(move |_, window, cx| {
                // 菜单先关闭并恢复焦点，再执行。
                let run = run.clone();
                window.defer(cx, move |window, cx| run(window, cx));
            });
        menu = menu.item(if action.danger { item.danger() } else { item });
    }
    menu
}

/// 行尾的 `⋯` 按钮和菜单。
pub(crate) fn row_menu(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    actions: Vec<MenuAction>,
) -> impl IntoElement {
    let actions = Rc::new(actions);
    Button::new(id.into())
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .accessibility_label(label.into())
        .dropdown_menu(move |menu, _, _| build_menu(menu, &actions))
}

// ---------------------------------------------------------------- 取值与解析

pub(crate) fn parse_decimal(text: &str, label: &str) -> Result<Decimal, String> {
    let cleaned = text.trim().replace(',', "");
    if cleaned.is_empty() {
        return Err(t!("form.required", field = label).into_owned());
    }
    cleaned
        .parse()
        .map_err(|_| t!("form.not_number", field = label).into_owned())
}

pub(crate) fn parse_optional_decimal(text: &str, label: &str) -> Result<Option<Decimal>, String> {
    if text.trim().is_empty() {
        Ok(None)
    } else {
        parse_decimal(text, label).map(Some)
    }
}

pub(crate) fn parse_date(text: &str, label: &str) -> Result<NaiveDate, String> {
    text.trim()
        .parse()
        .map_err(|_| t!("form.bad_date", field = label).into_owned())
}

pub(crate) fn parse_optional_date(text: &str, label: &str) -> Result<Option<NaiveDate>, String> {
    if text.trim().is_empty() {
        Ok(None)
    } else {
        parse_date(text, label).map(Some)
    }
}

/// 1–31 的「日」。
pub(crate) fn parse_day(text: &str, label: &str) -> Result<u32, String> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|day| (1..=31).contains(day))
        .ok_or_else(|| t!("form.bad_day", field = label).into_owned())
}

pub(crate) fn optional_text(text: String) -> Option<String> {
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// 输入框里的数字文本：整数不带小数点，保持原样。
pub(crate) fn decimal_text(value: Decimal) -> String {
    value.normalize().to_string()
}

/// 页面骨架：页头固定，正文滚动。
pub(crate) fn page(
    id: &'static str,
    header: impl IntoElement,
    body: impl IntoElement,
) -> AnyElement {
    v_flex()
        .id(id)
        .test_support()
        .size_full()
        .p_6()
        .gap_4()
        .child(header)
        .child(
            div()
                .id(SharedString::from(format!("{id}-body")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        )
        .into_any_element()
}

/// 带下拉菜单的按钮（「添加 ▾」之类）。
pub(crate) fn menu_button(button: Button, actions: Vec<MenuAction>) -> impl IntoElement {
    let actions = Rc::new(actions);
    button.dropdown_menu(move |menu, _, _| build_menu(menu, &actions))
}
