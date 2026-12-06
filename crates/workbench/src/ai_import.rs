//! 用 AI 录入记录：复制提示词 → 粘贴 AI 的回复 → 在编辑器里核对后保存。

use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    button::Button,
    h_flex,
    input::{Textarea, TextareaState},
    notification::Notification,
    v_flex,
};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _, ParentElement as _,
    Styled as _, TestSupportExt as _, Window, div, px,
};
use rust_i18n::t;

use crate::data_flow::show_problem;
use crate::shell::Shell;

pub(crate) struct AiImport {
    pub reply: Entity<TextareaState>,
    /// 上一次导入失败的原因，一条一行。
    pub problems: Vec<String>,
}

impl Shell {
    pub fn open_ai_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        if self.ledger.read(cx).ledger().accounts().is_empty() {
            return show_problem(
                window,
                cx,
                t!("ai.unavailable.title").to_string(),
                t!("ai.unavailable.description").to_string(),
            );
        }
        // 只在新建记录时可用：导入的结果会替换当前草稿。
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.draft.original().is_some())
        {
            return;
        }
        // 导入的结果会替换草稿；草稿里有手动改动时先确认。
        self.guard_unsaved(window, cx, |this, window, cx| {
            this.show_ai_import(window, cx)
        });
    }

    fn show_ai_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let reply =
            cx.new(|cx| TextareaState::new(window, cx).placeholder(t!("ai.paste.placeholder")));
        self.ai = Some(AiImport {
            reply,
            problems: Vec::new(),
        });

        let shell = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Some((reply, problems)) = shell
                .read(cx)
                .ai
                .as_ref()
                .map(|ai| (ai.reply.clone(), ai.problems.clone()))
            else {
                return dialog;
            };
            let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
            let copy_shell = shell.clone();
            let feedback_shell = shell.clone();
            let import_shell = shell.clone();
            let has_problems = !problems.is_empty();
            let content = v_flex()
                .id("ai-import")
                .test_support()
                .gap_3()
                .child(div().text_sm().text_color(muted).child(t!("ai.step1")))
                .child(
                    h_flex().child(
                        Button::new("ai-copy")
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .label(t!("ai.copy_prompt"))
                            .on_click(move |_, window, cx| {
                                copy_shell.update(cx, |shell, cx| shell.copy_ai_prompt(window, cx))
                            }),
                    ),
                )
                .child(div().text_sm().text_color(muted).child(t!("ai.step2")))
                .child(
                    div()
                        .id("ai-reply")
                        .test_support()
                        .h(px(220.))
                        .child(Textarea::new(&reply)),
                )
                .when(has_problems, |column| {
                    column
                        .child(
                            v_flex()
                                .id("ai-problems")
                                .test_support()
                                .gap_1()
                                .text_xs()
                                .text_color(danger)
                                .children(problems.into_iter().map(|line| div().child(line))),
                        )
                        .child(
                            h_flex().child(
                                Button::new("ai-feedback")
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .outline()
                                    .label(t!("ai.copy_feedback"))
                                    .on_click(move |_, window, cx| {
                                        feedback_shell.update(cx, |shell, cx| {
                                            shell.copy_ai_feedback(window, cx)
                                        })
                                    }),
                            ),
                        )
                })
                .child(
                    h_flex().justify_end().child(
                        Button::new("ai-import-run")
                            .label(t!("ai.import"))
                            .on_click(move |_, window, cx| {
                                import_shell.update(cx, |shell, cx| shell.run_ai_import(window, cx))
                            }),
                    ),
                );
            dialog.title(t!("ai.title")).w(px(640.)).child(content)
        });
    }

    fn copy_ai_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.ai_prompt(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        window.push_notification(Notification::success(t!("ai.prompt_copied")), cx);
    }

    /// 把上次失败的原因整理成给 AI 的话并复制。
    fn copy_ai_feedback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ai) = &self.ai else { return };
        if ai.problems.is_empty() {
            return;
        }
        let text = t!(
            "ai.feedback",
            problems = ai
                .problems
                .iter()
                .map(|line| format!("- {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
        .to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        window.push_notification(Notification::success(t!("ai.feedback_copied")), cx);
    }

    /// 第一个账户的名字（测试用）。
    #[doc(hidden)]
    pub fn first_account_name(&self, cx: &gpui_kit::App) -> String {
        self.ledger.read(cx).ledger().accounts()[0]
            .name()
            .to_owned()
    }

    /// 直接填入 AI 的回复（测试用；无头测试里文本域拿不到键盘焦点）。
    #[doc(hidden)]
    pub fn set_ai_reply(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ai) = &self.ai {
            let text = text.to_owned();
            ai.reply
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// 提示词（测试用，也是「复制提示词」复制的内容）。
    #[doc(hidden)]
    pub fn ai_prompt(&self, cx: &gpui_kit::App) -> String {
        ledger::ai::prompt(self.ledger.read(cx).ledger(), Local::now().date_naive())
    }

    fn run_ai_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ai) = &self.ai else { return };
        let reply = ai.reply.read(cx).value().to_string();
        let result = ledger::ai::parse_reply(
            self.ledger.read(cx).ledger(),
            &reply,
            Local::now().date_naive(),
        );
        match result {
            Err(error) => {
                if let Some(ai) = &mut self.ai {
                    ai.problems = error
                        .issues()
                        .iter()
                        .map(|issue| match issue.path() {
                            "" => issue.message().to_owned(),
                            path => {
                                t!("labelled", label = path, text = issue.message()).into_owned()
                            }
                        })
                        .collect();
                }
                cx.notify();
            }
            Ok(imported) => {
                self.ai = None;
                window.close_dialog(cx);
                self.open_imported_snapshot(imported, window, cx);
            }
        }
    }
}

use gpui_kit::prelude::FluentBuilder as _;
