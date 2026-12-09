use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _,
};
use rust_i18n::t;

use crate::preferences::{Appearance, DisplayCurrency, Language, RiseColor};
use crate::shell::Shell;
use crate::ui;

impl Shell {
    pub(crate) fn settings_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let shell = cx.entity();
        let preferences = self.preferences.clone();
        let language = {
            let selected = preferences.read(cx).language();
            setting_row(t!("settings.language")).child(
                ui::segmented("setting-language")
                    .children(Language::ALL.map(|option| {
                        ui::Toggle::new(SharedString::from(format!("language-{}", option.code())))
                            .label(option.label())
                            .tooltip(option.label())
                            .checked(option == selected)
                    }))
                    .on_click(move |checked, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            preferences
                                .update(cx, |p, cx| p.set_language(Language::ALL[index], cx));
                        }
                    }),
            )
        };

        let preferences = self.preferences.clone();
        let appearance = {
            let selected = preferences.read(cx).appearance();
            let options = [Appearance::System, Appearance::Light, Appearance::Dark];
            setting_row(t!("settings.appearance")).child(
                ui::segmented("setting-appearance")
                    .children(options.map(|option| {
                        ui::Toggle::new(SharedString::from(format!("appearance-{}", option.code())))
                            .label(option.label())
                            .tooltip(option.label())
                            .checked(option == selected)
                    }))
                    .on_click(move |checked, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            preferences.update(cx, |p, cx| p.set_appearance(options[index], cx));
                        }
                    }),
            )
        };

        let preferences = self.preferences.clone();
        let currency = {
            let selected = preferences.read(cx).currency();
            let options = [
                DisplayCurrency::Cny,
                DisplayCurrency::Usd,
                DisplayCurrency::Sgd,
            ];
            setting_row(t!("settings.currency")).child(
                ui::segmented("setting-currency")
                    .children(options.map(|option| {
                        ui::Toggle::new(SharedString::from(format!("currency-{}", option.code())))
                            .label(option.code())
                            .tooltip(option.code())
                            .checked(option == selected)
                    }))
                    .on_click(move |checked, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            preferences.update(cx, |p, cx| p.set_currency(options[index], cx));
                        }
                    }),
            )
        };

        let preferences = self.preferences.clone();
        let rise = {
            let selected = preferences.read(cx).rise_color();
            setting_row(t!("settings.rise_color")).child(
                ui::segmented("setting-rise-color")
                    .children(RiseColor::ALL.map(|option| {
                        ui::Toggle::new(SharedString::from(format!("rise-{}", option.code())))
                            .label(option.label())
                            .tooltip(option.label())
                            .checked(option == selected)
                    }))
                    .on_click(move |checked, _, cx| {
                        if let Some(index) = checked.iter().position(|on| *on) {
                            preferences
                                .update(cx, |p, cx| p.set_rise_color(RiseColor::ALL[index], cx));
                        }
                    }),
            )
        };

        let preferences = self.preferences.clone();
        let mut privacy = vec![
            setting_row(t!("settings.hide_on_blur")).child(
                Switch::new("setting-hide-on-blur")
                    .checked(preferences.read(cx).hide_on_blur())
                    .on_click(move |on, _, cx| {
                        preferences.update(cx, |p, cx| p.set_hide_on_blur(*on, cx));
                    }),
            ),
        ];
        if crate::platform::authenticator(cx).available() {
            let preferences = self.preferences.clone();
            privacy.push(
                setting_row(t!("settings.require_auth")).child(
                    Switch::new("setting-require-auth")
                        .checked(preferences.read(cx).require_auth())
                        .on_click(move |on, _, cx| {
                            preferences.update(cx, |p, cx| p.set_require_auth(*on, cx));
                        }),
                ),
            );
        }

        let preferences = self.preferences.clone();
        let reminder = {
            let enabled = preferences.read(cx).backup_reminder();
            setting_row(t!("settings.backup_reminder")).child(
                Switch::new("setting-backup-reminder")
                    .checked(enabled)
                    .on_click(move |on, _, cx| {
                        preferences.update(cx, |p, cx| p.set_backup_reminder(*on, cx));
                    }),
            )
        };

        let import = setting_button(
            t!("settings.import"),
            "settings-import",
            t!("settings.import.button"),
            {
                let shell = shell.clone();
                move |window, cx| shell.update(cx, |this, cx| this.import_backup(window, cx))
            },
        );
        let ledger = self.ledger.clone();
        let export = {
            let shell = shell.clone();
            let model = ledger.read(cx);
            let last_backup = model.last_backup();
            let enabled = self.ledger.read(cx).problem().is_none();
            setting_row(t!("settings.export")).child(
                h_flex()
                    .gap_2()
                    .when_some(last_backup, |row, date| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(t!("settings.export.last", date = date)),
                        )
                    })
                    .child(
                        Button::new("settings-export")
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("settings.export.button"))
                            .disabled(!enabled)
                            .on_click(move |_, window, cx| {
                                shell.update(cx, |this, cx| this.export_backup(window, cx))
                            }),
                    ),
            )
        };
        let clear_prices = setting_button(
            t!("settings.clear_prices"),
            "settings-clear-prices",
            t!("settings.clear_prices.button"),
            {
                let shell = shell.clone();
                move |window, cx| {
                    let shell = shell.clone();
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        let shell = shell.clone();
                        dialog
                            .title(t!("settings.clear_prices.title"))
                            .description(t!("settings.clear_prices.description"))
                            .show_cancel(true)
                            .ok_text(t!("settings.clear_prices.ok"))
                            .cancel_text(t!("common.cancel"))
                            .on_ok(move |_, _, cx| {
                                shell.update(cx, |this, cx| {
                                    this.market.update(cx, |market, cx| market.clear_cache(cx));
                                    this.refresh_market(false, cx);
                                });
                                true
                            })
                    });
                }
            },
        );
        let ledger = self.ledger.clone();
        let clear = {
            let enabled = ledger.read(cx).has_saved_data();
            setting_row(t!("settings.clear")).child(
                Button::new("settings-clear")
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .danger()
                    .label(t!("settings.clear.button"))
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        shell.update(cx, |this, cx| this.confirm_clear(window, cx))
                    }),
            )
        };

        let path = store::Store::data_dir().map_or_else(
            || t!("settings.data_location.unknown").to_string(),
            |path| path.display().to_string(),
        );
        let shell = cx.entity();
        let status = match &self.update_status {
            crate::update::UpdateStatus::Idle => t!("update.idle").to_string(),
            crate::update::UpdateStatus::Checking => t!("update.checking").to_string(),
            crate::update::UpdateStatus::Current => t!("update.current").to_string(),
            crate::update::UpdateStatus::Failed => t!("update.failed").to_string(),
            crate::update::UpdateStatus::Available {
                version,
                supported: true,
                ..
            } => t!("update.available", version = version).to_string(),
            crate::update::UpdateStatus::Available {
                version,
                supported: false,
                ..
            } => t!("update.unsupported", version = version).to_string(),
        };
        let release = match &self.update_status {
            crate::update::UpdateStatus::Available { notes, url, .. } => {
                Some((notes.clone(), url.clone()))
            }
            _ => None,
        };
        let about = [
            setting_row(crate::APP_NAME).child(
                h_flex()
                    .gap_2()
                    .child(env!("CARGO_PKG_VERSION"))
                    .child(ui::info_tip("about-info", t!("settings.about.info"))),
            ),
            setting_row(t!("settings.tools_data")).child(t!("settings.tools_data.value")),
            setting_row(t!("settings.data_location")).child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(path),
            ),
            setting_row(t!("update.title")).child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(status),
                    )
                    .child(
                        Button::new("check-updates")
                            .label(t!("update.check"))
                            .disabled(self.update_task.is_some())
                            .on_click(move |_, _, cx| {
                                shell.update(cx, |this, cx| this.check_updates(cx))
                            }),
                    ),
            ),
            div().when_some(release, |row, (notes, url)| {
                row.v_flex()
                    .gap_2()
                    .when(!notes.is_empty(), |row| {
                        row.child(div().text_sm().child(notes))
                    })
                    .child(
                        Button::new("open-release")
                            .label(t!("update.release"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
            }),
        ];

        let sections = [
            vec![language, currency, rise, appearance],
            privacy,
            vec![reminder, import, export, clear_prices, clear],
            Vec::from(about),
        ];
        v_flex()
            .id("settings")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_4()
            .children(sections.into_iter().zip(sections_titles()).enumerate().map(
                |(index, (rows, title))| {
                    ui::card(cx)
                        .id(("settings-section", index))
                        .test_support()
                        .gap_1()
                        .child(ui::section_header(title, None, None::<Div>, cx))
                        .children(rows)
                },
            ))
            .into_any_element()
    }
}

fn sections_titles() -> [SharedString; 4] {
    [
        t!("settings.section.display").into(),
        t!("settings.section.privacy").into(),
        t!("settings.section.data").into(),
        t!("settings.section.about").into(),
    ]
}

fn setting_row(label: impl Into<SharedString>) -> Div {
    h_flex()
        .w_full()
        .gap_4()
        .min_h_9()
        .justify_between()
        .text_sm()
        .child(label.into())
}

fn setting_button(
    title: impl Into<SharedString>,
    id: &'static str,
    label: impl Into<SharedString>,
    click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> Div {
    setting_row(title).child(
        Button::new(id)
            .h_8()
            .px_3()
            .rounded_lg()
            .label(label)
            .on_click(move |_, window, cx| click(window, cx)),
    )
}
