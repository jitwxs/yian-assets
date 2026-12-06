use chrono::{Datelike as _, Weekday};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    date_picker::DatePicker,
    h_flex,
    input::Input,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px,
};
use ledger::{AccountKind, Draft, Fiat, FormKind, Holding, identity, primary_amount};
use rust_i18n::t;

use crate::assets::quantity;
use crate::editor::{Editor, FieldInput, Row, addable};
use crate::format;
use crate::ledger_model::DataSource;
use crate::shell::Shell;
use crate::ui;

impl Shell {
    pub(crate) fn snapshots(
        &self,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.editor.is_some() {
            return self.editor_view(window, cx);
        }
        self.snapshot_list(cx)
    }

    fn snapshot_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let ledger = self.ledger.read(cx).ledger();
        if ledger.snapshots().is_empty() {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(t!("overview.no_records"))
                .child(
                    Button::new("record-empty-new")
                        .label(t!("palette.new_snapshot"))
                        .on_click(cx.listener(|this, _, window, cx| this.new_snapshot(window, cx))),
                )
                .into_any_element();
        }
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let hidden = preferences.amounts_hidden();
        let theme = cx.theme();
        let warning = theme.warning;

        let history = crate::valuations::history(cx);
        let valuations = &history.valuations;

        let annual = valuation::review(&history.points, valuation::Period::Year);
        let mut year = None;
        let mut rows = v_flex().gap_2();
        for (index, valuation) in valuations.iter().enumerate().rev() {
            let date = valuation.date();
            let net = valuation.net_worth();
            if year != Some(date.year()) {
                year = Some(date.year());
                let label = date.year().to_string();
                let change = annual
                    .iter()
                    .find(|row| row.label == label)
                    .and_then(|row| row.percent)
                    .map(|p| ui::change_percent(p, cx));
                rows = rows.child(
                    h_flex()
                        .gap_3()
                        .id(SharedString::from(format!("record-year-{label}")))
                        .test_support()
                        .pt_2()
                        .child(ui::caption(label, cx))
                        .children(change),
                );
            }
            let change = index.checked_sub(1).map(|previous| {
                let (delta, percent) = valuation::change(valuations[previous].net_worth(), net);
                percent.map_or_else(
                    || ui::change(delta, None, currency, hidden, cx),
                    |percent| ui::change_percent(percent, cx),
                )
            });
            let snapshot = ledger
                .snapshot(date)
                .expect("valuation belongs to a record");
            let count = snapshot.positions().len();
            let accounts = snapshot
                .positions()
                .iter()
                .map(|position| position.account())
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            let weekday = match date.weekday() {
                Weekday::Mon => t!("weekday.monday"),
                Weekday::Tue => t!("weekday.tuesday"),
                Weekday::Wed => t!("weekday.wednesday"),
                Weekday::Thu => t!("weekday.thursday"),
                Weekday::Fri => t!("weekday.friday"),
                Weekday::Sat => t!("weekday.saturday"),
                Weekday::Sun => t!("weekday.sunday"),
            };
            let missing = valuation.missing();
            let stale = valuation.stale_price_days(date);
            let last = valuations.len() <= 1;
            let shell = cx.weak_entity();
            let context_shell = shell.clone();
            rows = rows.child(
                h_flex()
                    .id(SharedString::from(format!("record-{date}")))
                    .role(Role::Row)
                    .aria_label(date.to_string())
                    .test_support()
                    .h(px(60.))
                    .px_4()
                    .gap_4()
                    .rounded(px(12.))
                    .bg(theme.secondary)
                    .child(
                        v_flex()
                            .w_24()
                            .child(ui::title_number(date.format("%m-%d").to_string()))
                            .child(ui::caption(weekday, cx)),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .justify_center()
                            .gap_3()
                            .child(ui::amount(net, currency, hidden))
                            .children(change),
                    )
                    .child(
                        v_flex()
                            .w(px(156.))
                            .items_end()
                            .child(ui::caption(
                                t!("records.summary", count = count, accounts = accounts),
                                cx,
                            ))
                            .children(if missing > 0 {
                                Some(
                                    ui::caption(t!("records.missing", count = missing), cx)
                                        .text_color(warning),
                                )
                            } else {
                                stale.map(|days| ui::caption(t!("records.stale", days = days), cx))
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("record-menu-{date}")))
                            .ghost()
                            .small()
                            .icon(IconName::Ellipsis)
                            .accessibility_label(t!("records.actions"))
                            .dropdown_menu(move |menu, _, _| record_menu(menu, date, last, &shell)),
                    )
                    .on_click(
                        cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                            if event.click_count() == 2 {
                                this.open_editor(Some(date), window, cx);
                            }
                        }),
                    )
                    .context_menu(move |menu, _, _| record_menu(menu, date, last, &context_shell)),
            );
        }

        v_flex()
            .id("snapshot-list")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_2()
            .child(rows)
            .into_any_element()
    }

    fn editor_view(&self, window: &gpui_kit::Window, cx: &mut Context<Self>) -> AnyElement {
        let editor = self.editor.as_ref().expect("checked by caller");
        let in_demo = self.ledger.read(cx).source() == DataSource::Demo;
        let theme = cx.theme();
        let foreground = theme.foreground;
        let (muted, border, danger, warning, active_bg) = (
            theme.muted_foreground,
            theme.border,
            theme.danger,
            theme.warning,
            theme.list_active,
        );

        // 日期就在旁边的日期控件里，标题不再重复。
        let title = if editor.draft.original().is_some() {
            t!("editor.title.edit")
        } else {
            t!("palette.new_snapshot")
        };
        let issue_count = if editor.show_errors {
            editor.issues.len()
                + editor.rows.iter().filter(|row| row.error.is_some()).count()
                + usize::from(editor.date_error.is_some())
        } else {
            0
        };
        let ai_disabled = editor.draft.original().is_some();
        let top = h_flex()
            .px_4()
            .py_2()
            .gap_3()
            .border_b_1()
            .border_color(border)
            .child(div().text_lg().child(title))
            .child(
                div()
                    .id("editor-date")
                    .test_support()
                    .w_40()
                    .child(DatePicker::new(&editor.date_picker).small()),
            )
            .when_some(
                editor.date_error.clone().filter(|_| editor.show_errors),
                |row, error| row.child(ui::info_tip("record-date-error", error)),
            )
            .child(div().flex_1())
            .when(in_demo, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(warning)
                        .child(t!("editor.demo_readonly")),
                )
            })
            .child(
                Button::new("editor-ai")
                    .ghost()
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .label(t!("editor.ai_fill"))
                    .disabled(ai_disabled)
                    .on_click(cx.listener(|this, _, window, cx| this.open_ai_import(window, cx))),
            )
            .when(issue_count > 0, |row| {
                row.child(
                    Button::new("editor-issue-jump")
                        .ghost()
                        .h_8()
                        .px_3()
                        .rounded_lg()
                        .label(t!("editor.issues", count = issue_count))
                        .text_color(danger)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let ix = this
                                .editor
                                .as_ref()
                                .filter(|editor| !editor.issues.is_empty())
                                .map(|_| 0);
                            this.focus_editor_issue(ix, window, cx);
                        })),
                )
            })
            .child(
                Button::new("editor-cancel")
                    .outline()
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .label(t!("common.cancel"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_editor(window, cx))),
            )
            .child(
                Button::new("editor-save")
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .label(t!("common.save"))
                    .disabled(in_demo)
                    .on_click(cx.listener(|this, _, window, cx| this.save_editor(window, cx))),
            );
        let mut list = v_flex().gap_1().p_2();
        for account in editor.draft.accounts() {
            let name = account.name().to_owned();
            let changed = editor.is_changed(&name);
            let reviewed = editor.reviewed.contains(&name);
            let invalid = editor.show_errors
                && ((editor.account.as_deref() == Some(account.name()) && editor.has_row_errors())
                    || editor.issues.iter().any(|issue| {
                        Draft::position_index(issue.path())
                            .and_then(|index| editor.draft.position(index))
                            .is_some_and(|position| position.account() == account.name())
                    }));
            let (mark, status_color, name_color) = if invalid {
                ("!", danger, foreground)
            } else if reviewed {
                ("✓", muted, muted)
            } else if changed {
                ("●", foreground, foreground)
            } else {
                ("○", muted, foreground)
            };
            let selected = editor.account.as_deref() == Some(account.name());
            let picked = name.clone();
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("editor-account-{name}")))
                    .test_support()
                    .px_2()
                    .py_1p5()
                    .gap_2()
                    .rounded_md()
                    .items_center()
                    .cursor_pointer()
                    .when(selected, |row| row.bg(active_bg))
                    .child(
                        ui::account_avatar(account, cx)
                            .size_6()
                            .opacity(if reviewed { 0.52 } else { 1. }),
                    )
                    .child(
                        div()
                            .w(px(14.))
                            .text_xs()
                            .text_color(status_color)
                            .child(mark),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(name_color)
                            .when(!reviewed, |name| {
                                name.font_weight(gpui_kit::FontWeight::MEDIUM)
                            })
                            .child(name),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_editor_account(&picked, window, cx)
                    })),
            );
        }
        list = list.child(match &editor.adding {
            None => Button::new("editor-new-account")
                .ghost()
                .h_8()
                .px_3()
                .rounded_lg()
                .label(t!("editor.new_account"))
                .on_click(cx.listener(|this, _, window, cx| this.begin_new_account(window, cx)))
                .into_any_element(),
            Some(adding) => v_flex()
                .gap_2()
                .p_2()
                .border_1()
                .border_color(border)
                .rounded_md()
                .child(
                    div()
                        .id("new-account-name")
                        .test_support()
                        .child(Input::new(&adding.name)),
                )
                .child(
                    ui::segmented("new-account-kind")
                        .children(AccountKind::ALL.iter().enumerate().map(|(index, kind)| {
                            ui::Toggle::new(SharedString::from(format!("kind-{index}")))
                                .label(kind.label())
                                .checked(index == adding.kind)
                        }))
                        .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                            if let Some(index) = checked.iter().position(|on| *on) {
                                this.set_new_account_kind(index, cx);
                            }
                        })),
                )
                .child(
                    ui::segmented("new-account-region")
                        .children(crate::editor::REGIONS.iter().enumerate().map(
                            |(index, region)| {
                                ui::Toggle::new(SharedString::from(format!("region-{index}")))
                                    .label(region.label())
                                    .checked(index == adding.region)
                            },
                        ))
                        .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                            if let Some(index) = checked.iter().position(|on| *on) {
                                this.set_new_account_region(index, cx);
                            }
                        })),
                )
                .when_some(adding.error.clone(), |column, error| {
                    column.child(div().text_xs().text_color(danger).child(error))
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("new-account-add")
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .label(t!("common.add"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_new_account(window, cx)
                                })),
                        )
                        .child(
                            Button::new("new-account-cancel")
                                .ghost()
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .label(t!("common.cancel"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.cancel_new_account(cx)),
                                ),
                        ),
                )
                .into_any_element(),
        });

        let left = v_flex()
            .w(px(260.))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(border)
            .child(
                div()
                    .id("editor-accounts")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(list),
            )
            .child(h_flex().px_3().pb_3().child(self.privacy_button(false, cx)));

        let right = self.editor_form(editor, window, cx);

        v_flex()
            .id("snapshot-editor")
            .test_support()
            .size_full()
            .key_context("RecordEditor")
            .on_action(
                cx.listener(|this, _: &crate::actions::ConfirmAccount, window, cx| {
                    this.mark_reviewed(window, cx)
                }),
            )
            .child(top)
            .when(
                !editor.import_notes.is_empty() || !editor.import_unresolved.is_empty(),
                |column| column.child(self.import_banner(editor, cx)),
            )
            .child(h_flex().flex_1().min_h_0().child(left).child(right))
            .into_any_element()
    }

    fn import_banner(&self, editor: &Editor, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let hidden = self.preferences.read(cx).amounts_hidden();
        v_flex()
            .id("import-banner")
            .test_support()
            .px_4()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .child(
                Button::new("ai-notes-toggle")
                    .ghost()
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .label(t!(
                        "editor.ai_notes",
                        count = editor.import_notes.len() + editor.import_unresolved.len()
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(editor) = &mut this.editor {
                            editor.notes_open = !editor.notes_open;
                            cx.notify();
                        }
                    })),
            )
            .when(editor.notes_open, |column| {
                column
                    .children(editor.import_notes.iter().map(|line| {
                        div().text_color(theme.muted_foreground).child(if hidden {
                            format::HIDDEN.to_owned()
                        } else {
                            line.clone()
                        })
                    }))
                    .children(
                        editor
                            .import_unresolved
                            .iter()
                            .enumerate()
                            .map(|(index, line)| {
                                h_flex()
                                    .gap_3()
                                    .text_color(theme.warning)
                                    .child(if hidden {
                                        format::HIDDEN.to_owned()
                                    } else {
                                        line.clone()
                                    })
                                    .child(
                                        Button::new(("ai-ignore", index))
                                            .ghost()
                                            .h_8()
                                            .px_3()
                                            .rounded_lg()
                                            .label(t!("editor.ignore"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(editor) = &mut this.editor
                                                    && index < editor.import_unresolved.len()
                                                {
                                                    editor.import_unresolved.remove(index);
                                                    cx.notify();
                                                }
                                            })),
                                    )
                            }),
                    )
            })
            .into_any_element()
    }

    fn editor_form(
        &self,
        editor: &Editor,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, danger) = (theme.muted_foreground, theme.border, theme.danger);

        let Some(account) = editor.account() else {
            return div()
                .p_6()
                .text_color(muted)
                .child(t!("editor.no_accounts"))
                .into_any_element();
        };
        let name = account.name().to_owned();
        let base = editor.draft.base_holdings_of(&name);

        // 上期有、这一期已经没有的持仓，单独列出来，免得漏掉。
        let mut current: Vec<_> = editor
            .draft
            .holdings_of(&name)
            .map(|(_, holding)| holding)
            .collect();
        let mut matches = vec![false; base.len()];
        for (before, matched) in base.iter().zip(&mut matches) {
            if let Some(found) = current.iter().position(|holding| holding == before) {
                current.remove(found);
                *matched = true;
            }
        }
        let mut current_keys: Vec<_> = current.into_iter().map(identity).collect();
        let mut occurrences = std::collections::BTreeMap::new();
        let removed: Vec<_> = base
            .iter()
            .zip(matches)
            .filter_map(|(before, matched)| {
                let key = identity(before);
                // 同名定期和金条可重复，序号仅在同一账户的同一持仓身份内区分副本。
                let occurrence = occurrences.entry(key.clone()).or_insert(0usize);
                *occurrence += 1;
                if matched {
                    return None;
                }
                if let Some(found) = current_keys.iter().position(|existing| existing == &key) {
                    current_keys.remove(found);
                    return None;
                }
                let id = SharedString::from(format!("undo-holding-{name}:{key}:{occurrence}"));
                Some((id, (*before).clone()))
            })
            .collect();
        let hidden = self.preferences.read(cx).amounts_hidden();

        let mut rows = v_flex().gap_4();
        for (row_index, row) in editor.rows.iter().enumerate() {
            rows = rows.child(self.editor_row(editor, row_index, row, &base, window, cx));
        }

        let mut adders = h_flex().gap_2().flex_wrap();
        for kind in addable(account.kind()) {
            let kind = *kind;
            adders = adders.child(
                Button::new(SharedString::from(format!("add-{kind:?}")))
                    .outline()
                    .h_8()
                    .px_3()
                    .rounded_lg()
                    .label(t!("editor.add_holding", kind = kind.title()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.add_editor_row(kind, window, cx)
                    })),
            );
        }

        let issues: Vec<AnyElement> = if editor.show_errors {
            editor
                .issues
                .iter()
                .enumerate()
                .map(|(index, issue)| {
                    let target = Draft::position_index(issue.path())
                        .and_then(|index| editor.draft.position(index))
                        .map(|position| position.account().to_owned());
                    let text = t!(
                        "editor.issue_with_path",
                        message = issue.message(),
                        path = issue.path()
                    )
                    .into_owned();
                    match target {
                        Some(_) => {
                            Button::new(SharedString::from(format!("issue-{}", issue.path())))
                                .ghost()
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .label(text)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.focus_editor_issue(Some(index), window, cx)
                                }))
                                .into_any_element()
                        }
                        None => div()
                            .text_sm()
                            .text_color(danger)
                            .child(text)
                            .into_any_element(),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                v_flex()
                    .id("editor-form")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(div().text_lg().child(name))
                            .child(div().text_xs().text_color(muted).child(format!(
                                "{} · {}",
                                account.kind().label(),
                                account.region().label()
                            ))),
                    )
                    .child(rows)
                    .when(!removed.is_empty(), |column| {
                        column.child(
                            v_flex()
                                .id("editor-removed")
                                .test_support()
                                .gap_1()
                                .children(removed.into_iter().map(|(id, before)| {
                                    let prior = if hidden {
                                        format::HIDDEN.to_owned()
                                    } else {
                                        quantity(&before)
                                    };
                                    h_flex()
                                        .gap_3()
                                        .py_1()
                                        .border_b_1()
                                        .border_color(border)
                                        .text_sm()
                                        .text_color(muted)
                                        .child(
                                            div()
                                                .w(gpui_kit::rems(7.))
                                                .line_through()
                                                .child(before.label()),
                                        )
                                        .child(
                                            div()
                                                .w(gpui_kit::rems(7.))
                                                .text_right()
                                                .line_through()
                                                .child(prior),
                                        )
                                        .child(div().flex_1().line_through().child("—"))
                                        .child(
                                            Button::new(id)
                                                .ghost()
                                                .h_8()
                                                .px_3()
                                                .rounded_lg()
                                                .label(t!("common.undo"))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.restore_editor_holding(
                                                            before.clone(),
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                )),
                                        )
                                })),
                        )
                    })
                    .child(adders)
                    .when(!issues.is_empty(), |column| {
                        column.child(
                            v_flex()
                                .id("editor-issues")
                                .test_support()
                                .gap_1()
                                .children(issues),
                        )
                    }),
            )
            .child(
                h_flex()
                    .justify_between()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Button::new("editor-previous")
                            .ghost()
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("editor.previous"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.step_editor_account(-1, window, cx)
                            })),
                    )
                    .child(
                        ui::caption(
                            format!(
                                "{} / {}",
                                editor.reviewed_count(),
                                editor.draft.accounts().len()
                            ),
                            cx,
                        )
                        .id("editor-progress")
                        .test_support(),
                    )
                    .child(
                        Button::new("editor-reviewed")
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("editor.next"))
                            .tooltip(t!("editor.next.tooltip"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.mark_reviewed(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn editor_row(
        &self,
        editor: &Editor,
        row_index: usize,
        row: &Row,
        base: &[&Holding],
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let kind = row.form.kind();
        let amount_field = match kind {
            FormKind::Fiat | FormKind::Crypto | FormKind::Gold => 0,
            FormKind::GoldBar | FormKind::Stock | FormKind::TermDeposit => 1,
            FormKind::Fund => 2,
        };
        let current = row
            .index
            .and_then(|index| editor.draft.position(index))
            .map(|p| p.holding());
        let previous = current.and_then(|holding| {
            let key = identity(holding);
            base.iter()
                .copied()
                .find(|candidate| identity(candidate) == key)
        });
        let hidden = self.preferences.read(cx).amounts_hidden();
        let previous_text = previous.map_or("—".to_owned(), |before| {
            if hidden {
                format::HIDDEN.to_owned()
            } else {
                quantity(before)
            }
        });
        let change = current
            .zip(previous)
            .map(|(now, before)| primary_amount(now) - primary_amount(before));
        let name = current.map_or_else(|| kind.title().into_owned(), holding_name);
        let change = change.map(|delta| ui::quantity_change(delta, hidden, cx));
        // 定期填了年化就当场算出到期收益。
        let interest = match row.form.to_holding() {
            Ok(Holding::TermDeposit(deposit)) => deposit
                .expected_return()
                .map(|value| ui::money(value, deposit.currency(), hidden)),
            _ => None,
        };
        let invalid = editor.show_errors
            && (row.error.is_some()
                || row.index.is_some_and(|position| {
                    editor
                        .issues
                        .iter()
                        .any(|issue| Draft::position_index(issue.path()) == Some(position))
                }));
        let picker =
            |id: &'static str,
             label,
             options: Vec<&'static str>,
             selected,
             select: fn(&mut Shell, usize, usize, &mut Context<Shell>)| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().text_color(muted).child(label))
                    .child(
                        ui::segmented(SharedString::from(format!("{id}-{row_index}")))
                            .children(options.iter().enumerate().map(|(index, option)| {
                                ui::Toggle::new(SharedString::from(format!(
                                    "{id}-{row_index}-{index}"
                                )))
                                .label(*option)
                                .checked(index == selected)
                            }))
                            .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                                if let Some(index) = checked.iter().position(|on| *on) {
                                    select(this, row_index, index, cx);
                                }
                            })),
                    )
            };
        let choice = kind.choice().map(|(label, options)| {
            picker(
                "choice",
                label,
                options,
                row.form.choice_index(),
                Self::set_row_choice,
            )
        });
        let cost_currency = (kind == FormKind::Crypto).then(|| {
            let selected = Fiat::ALL
                .iter()
                .position(|&currency| currency == row.form.crypto_cost_currency())
                .expect("all supported cost currencies are selectable");
            picker(
                "cost-currency",
                t!("editor.cost_currency"),
                Fiat::ALL.iter().map(|currency| currency.code()).collect(),
                selected,
                Self::set_row_crypto_cost_currency,
            )
        });

        let fields =
            kind.labels().into_iter().zip(&row.inputs).enumerate().map(
                |(field, (label, input))| {
                    v_flex()
                        .gap_1()
                        .min_w_24()
                        .flex_1()
                        .child(div().text_xs().text_color(muted).child(
                            if kind.is_optional(field) {
                                t!("editor.optional", field = label)
                            } else {
                                label
                            },
                        ))
                        .child(
                            div()
                                .id(SharedString::from(format!("field-{row_index}-{field}")))
                                .test_support()
                                .when(invalid, |field| {
                                    field.border_1().border_color(danger).rounded_md()
                                })
                                .child(match input {
                                    FieldInput::Text(input) => Input::new(input)
                                        .small()
                                        .when(field == amount_field, |input| {
                                            input
                                                .font_features(ui::tabular_numbers())
                                                .text_size(px(20.))
                                        })
                                        .into_any_element(),
                                    // 选填的日期可以清空，必填的不行。
                                    FieldInput::Date(state) => DatePicker::new(state)
                                        .small()
                                        .placeholder(t!("editor.choose_date"))
                                        .cleanable(kind.is_optional(field))
                                        .into_any_element(),
                                }),
                        )
                },
            );

        let focused = row
            .inputs
            .iter()
            .any(|input| input.focus_handle(cx).is_focused(window));
        ui::card(cx)
            .id(SharedString::from(format!("row-{row_index}")))
            .test_support()
            .p_3()
            .gap_2()
            .when(focused, |card| card.bg(cx.theme().list_active))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        current
                            .map_or_else(
                                || ui::form_avatar(kind, cx),
                                |holding| ui::holding_avatar(holding, editor.account(), cx),
                            )
                            .size_6(),
                    )
                    .child(div().flex_1().text_sm().child(name))
                    .child(ui::caption(
                        t!("editor.previous_value", value = previous_text),
                        cx,
                    ))
                    .children(change)
                    .child(
                        Button::new(SharedString::from(format!("remove-{row_index}")))
                            .ghost()
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("common.remove"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_editor_row(row_index, window, cx)
                            })),
                    ),
            )
            .children(choice)
            .child(h_flex().items_end().gap_2().flex_wrap().children(fields))
            .children(
                interest.map(|interest| {
                    ui::caption(t!("editor.term_interest", interest = interest), cx)
                }),
            )
            .children(cost_currency)
            .when_some(
                row.error.clone().filter(|_| editor.show_errors),
                |column, error| column.child(div().text_xs().text_color(danger).child(error)),
            )
            .into_any_element()
    }
}

fn holding_name(holding: &Holding) -> String {
    match holding {
        Holding::Fiat(balance) => balance.currency().code(),
        Holding::Crypto(coin) => coin.asset().code(),
        Holding::Stock(stock) => stock.symbol().code(),
        Holding::Fund(fund) => fund.name(),
        Holding::TermDeposit(term) => term.name(),
        Holding::GoldBar(bar) => bar.name(),
        Holding::Gold(_) => return t!("asset_class.gold").into_owned(),
    }
    .to_owned()
}

fn record_menu(
    menu: PopupMenu,
    date: chrono::NaiveDate,
    last: bool,
    shell: &gpui_kit::WeakEntity<Shell>,
) -> PopupMenu {
    let edit = shell.clone();
    let delete = shell.clone();
    menu.item(
        PopupMenuItem::new(t!("common.edit")).on_click(move |_, window, cx| {
            let edit = edit.clone();
            window.defer(cx, move |window, cx| {
                edit.update(cx, |this, cx| this.open_editor(Some(date), window, cx))
                    .ok();
            });
        }),
    )
    .item(
        PopupMenuItem::new(t!("common.delete"))
            .danger()
            .disabled(last)
            .on_click(move |_, window, cx| {
                let delete = delete.clone();
                window.defer(cx, move |window, cx| {
                    delete
                        .update(cx, |this, cx| {
                            this.confirm_delete_snapshot(date, window, cx)
                        })
                        .ok();
                });
            }),
    )
}
