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
use ledger::{Draft, Fiat, FormKind, Holding, identity, primary_amount};
use rust_i18n::t;

use crate::assets::quantity;
use crate::editor::{Editor, Row, SheetTarget, addable, primary_field};
use crate::format;
use crate::ledger_model::DataSource;
use crate::shell::Shell;
use crate::tools::common::{MenuAction, menu_button, row_menu};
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
        list = list.child(
            Button::new("editor-new-account")
                .ghost()
                .h_8()
                .px_3()
                .rounded_lg()
                .icon(IconName::Plus)
                .label(t!("editor.new_account"))
                .on_click(cx.listener(|this, _, window, cx| this.open_new_account(window, cx))),
        );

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

        let header = h_flex()
            .px_2()
            .pb_1()
            .gap_3()
            .border_b_1()
            .border_color(border)
            .text_xs()
            .text_color(muted)
            .child(div().flex_1().min_w_0().child(t!("editor.column.holding")))
            .child(
                div()
                    .w(PREVIOUS_WIDTH)
                    .text_right()
                    .child(t!("editor.column.previous")),
            )
            .child(div().w(CURRENT_WIDTH).child(t!("editor.column.current")))
            .child(
                div()
                    .w(CHANGE_WIDTH)
                    .text_right()
                    .child(t!("editor.column.change")),
            )
            .child(div().w(MENU_WIDTH));
        let empty = editor.rows.is_empty() && removed.is_empty();
        let mut table = v_flex().id("editor-holdings").test_support().child(header);
        for (row_index, row) in editor.rows.iter().enumerate() {
            table = table.child(self.editor_row(editor, row_index, row, &base, window, cx));
        }
        if !removed.is_empty() {
            table = table.child(v_flex().id("editor-removed").test_support().children(
                removed.into_iter().map(|(id, before)| {
                    let prior = if hidden {
                        format::HIDDEN.to_owned()
                    } else {
                        quantity(&before)
                    };
                    h_flex()
                        .px_2()
                        .py_2()
                        .gap_3()
                        .items_center()
                        .border_b_1()
                        .border_color(border)
                        .text_sm()
                        .text_color(muted)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .child(
                                    ui::holding_avatar(&before, Some(account), cx)
                                        .size_6()
                                        .opacity(0.52),
                                )
                                .child(
                                    div().truncate().line_through().child(holding_name(&before)),
                                ),
                        )
                        .child(
                            div()
                                .w(PREVIOUS_WIDTH)
                                .text_right()
                                .line_through()
                                .child(prior),
                        )
                        .child(div().w(CURRENT_WIDTH).child(t!("editor.removed")))
                        .child(
                            h_flex().w(CHANGE_WIDTH + MENU_WIDTH).justify_end().child(
                                Button::new(id)
                                    .ghost()
                                    .small()
                                    .label(t!("common.undo"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.restore_editor_holding(before.clone(), window, cx)
                                    })),
                            ),
                        )
                }),
            ));
        }
        if empty {
            table = table.child(
                div()
                    .id("editor-no-holdings")
                    .test_support()
                    .px_2()
                    .py_4()
                    .text_sm()
                    .text_color(muted)
                    .child(t!("editor.no_holdings")),
            );
        }

        let kinds = addable(account.kind());
        let add_button = Button::new("add-holding")
            .outline()
            .h_8()
            .px_3()
            .rounded_lg()
            .icon(IconName::Plus);
        let adder = if let [kind] = kinds {
            let kind = *kind;
            add_button
                .label(t!("editor.add_holding", kind = kind.title()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_holding_sheet(SheetTarget::New(kind), window, cx)
                }))
                .into_any_element()
        } else {
            let shell = cx.weak_entity();
            let actions = kinds
                .iter()
                .map(|&kind| {
                    let shell = shell.clone();
                    MenuAction::new(kind.title(), move |window, cx| {
                        shell
                            .update(cx, |this, cx| {
                                this.open_holding_sheet(SheetTarget::New(kind), window, cx)
                            })
                            .ok();
                    })
                })
                .collect();
            menu_button(add_button.label(t!("editor.add_holding_menu")), actions).into_any_element()
        };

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
                    .child(table)
                    .child(h_flex().child(adder))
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
        let theme = cx.theme();
        let (muted, danger, border, hover, active) = (
            theme.muted_foreground,
            theme.danger,
            theme.border,
            theme.list_hover,
            theme.list_active,
        );
        let kind = row.form.kind();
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
            .map(|(now, before)| primary_amount(now) - primary_amount(before))
            .map(|delta| ui::quantity_change(delta, hidden, cx));
        let name = current.map_or_else(|| kind.title().into_owned(), holding_name);
        let error = row.error.clone().filter(|_| editor.show_errors);
        let invalid = editor.show_errors
            && (row.error.is_some() || row.index.is_some_and(|index| editor.has_issue(index)));
        let detail = current.map_or_else(
            || kind.title().into_owned(),
            |holding| holding_detail(holding, hidden),
        );
        let focused = row.focus_handle(cx).is_focused(window);
        let unit = crate::holding_sheet::unit(&row.form);
        let avatar = current
            .map_or_else(
                || ui::form_avatar(kind, cx),
                |holding| ui::holding_avatar(holding, editor.account(), cx),
            )
            .size_6();
        let shell = cx.weak_entity();
        let open = {
            let shell = shell.clone();
            MenuAction::new(t!("editor.edit_details"), move |window, cx| {
                shell
                    .update(cx, |this, cx| {
                        this.open_holding_sheet(SheetTarget::Row(row_index), window, cx)
                    })
                    .ok();
            })
        };
        let remove = MenuAction::new(t!("common.remove"), move |window, cx| {
            shell
                .update(cx, |this, cx| this.remove_editor_row(row_index, window, cx))
                .ok();
        })
        .danger();

        h_flex()
            .id(SharedString::from(format!("row-{row_index}")))
            .test_support()
            .px_2()
            .py_1p5()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(border)
            .when(focused, |row| row.bg(active))
            .child(
                h_flex()
                    .id(SharedString::from(format!("row-open-{row_index}")))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .rounded_md()
                    .items_center()
                    .hover(|cell| cell.bg(hover))
                    .child(avatar)
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(name))
                            .child(match error {
                                Some(error) => div().text_xs().text_color(danger).child(error),
                                None => div().text_xs().text_color(muted).truncate().child(detail),
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_holding_sheet(SheetTarget::Row(row_index), window, cx)
                    })),
            )
            .child(
                div()
                    .w(PREVIOUS_WIDTH)
                    .text_right()
                    .text_sm()
                    .text_color(muted)
                    .font_features(ui::tabular_numbers())
                    .child(previous_text),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "field-{row_index}-{}",
                        primary_field(kind)
                    )))
                    .test_support()
                    .w(CURRENT_WIDTH)
                    .when(invalid, |field| {
                        field.border_1().border_color(danger).rounded_md()
                    })
                    .child(
                        Input::new(&row.input)
                            .small()
                            .font_features(ui::tabular_numbers())
                            .suffix(div().text_xs().text_color(muted).child(unit)),
                    ),
            )
            .child(
                h_flex()
                    .w(CHANGE_WIDTH)
                    .justify_end()
                    .text_sm()
                    .children(change),
            )
            .child(div().w(MENU_WIDTH).child(row_menu(
                SharedString::from(format!("row-menu-{row_index}")),
                t!("editor.row_actions", name = holding_label(current, kind)),
                vec![open, remove],
            )))
            .into_any_element()
    }
}

const PREVIOUS_WIDTH: gpui_kit::Pixels = px(132.);
const CURRENT_WIDTH: gpui_kit::Pixels = px(176.);
const CHANGE_WIDTH: gpui_kit::Pixels = px(96.);
const MENU_WIDTH: gpui_kit::Pixels = px(28.);

fn holding_label(holding: Option<&Holding>, kind: FormKind) -> String {
    holding.map_or_else(|| kind.title().into_owned(), holding_name)
}

/// 表格里名称下面的一行：种类，以及详情里才改的那些字段的当前值。
fn holding_detail(holding: &Holding, hidden: bool) -> String {
    let number = |value: rust_decimal::Decimal| {
        if hidden {
            format::HIDDEN.to_owned()
        } else {
            format::group_digits(&value.normalize().to_string())
        }
    };
    let mut parts = vec![FormKind::of(holding).title().into_owned()];
    match holding {
        Holding::Fiat(_) | Holding::Gold(_) => {}
        Holding::Crypto(coin) => {
            if let (Some(cost), Some(currency)) = (coin.unit_cost(), coin.cost_currency()) {
                parts.push(
                    t!(
                        "editor.detail.unit_cost",
                        cost = number(cost),
                        currency = currency.code()
                    )
                    .into_owned(),
                );
            }
        }
        Holding::GoldBar(bar) => {
            if let Some(cost) = bar.cost() {
                parts.push(
                    t!(
                        "editor.detail.cost",
                        cost = number(cost),
                        currency = Fiat::Cny.code()
                    )
                    .into_owned(),
                );
            }
        }
        Holding::Stock(stock) => parts.push(
            t!(
                "editor.detail.cost",
                cost = number(stock.total_cost()),
                currency = stock.cost_currency().code()
            )
            .into_owned(),
        ),
        Holding::Fund(fund) => {
            parts.push(fund.code().to_owned());
            parts.push(t!("editor.detail.nav", nav = fund.nav().normalize()).into_owned());
            if let Some(date) = fund.nav_date() {
                parts.push(date.to_string());
            }
        }
        Holding::TermDeposit(term) => {
            parts.push(match term.start_date() {
                Some(start) => format!("{start} → {}", term.maturity_date()),
                None => format!("→ {}", term.maturity_date()),
            });
            if let Some(apr) = term.apr() {
                parts.push(t!("editor.detail.apr", apr = apr.normalize()).into_owned());
            }
        }
    }
    parts.join(" · ")
}

pub(crate) fn holding_name(holding: &Holding) -> String {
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
