//! 导入、导出、清空和演示：把账本模型和文件对话框、确认框接在一起。

use rust_i18n::t;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::{WindowExt as _, button::ButtonVariant, notification::Notification};
use gpui_kit::{Context, PathPromptOptions, Window};
use ledger::ValidationError;

use crate::ledger_model::ImportError;
use crate::shell::Shell;

/// 错误对话框里最多列出的问题数，其余只给个数。
const MAX_LISTED_ISSUES: usize = 8;

impl Shell {
    pub fn start_demo(&mut self, cx: &mut Context<Self>) {
        self.ledger.update(cx, |model, cx| model.start_demo(cx));
    }

    pub fn exit_demo(&mut self, cx: &mut Context<Self>) {
        self.ledger.update(cx, |model, cx| model.exit_demo(cx));
    }

    /// 选一个备份文件并导入。已有本机账本时先确认。
    pub fn import_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("data.import.prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = file_name(&path);
            let read = std::fs::read_to_string(&path);
            this.update_in(cx, |this, window, cx| match read {
                Ok(text) => this.import_text(&name, text, window, cx),
                Err(error) => show_problem(
                    window,
                    cx,
                    t!("data.read_failed", name = name).to_string(),
                    error.to_string(),
                ),
            })
            .ok();
        })
        .detach();
    }

    /// 导入一份备份的文本。已有本机账本时先确认替换。
    pub fn import_text(
        &mut self,
        name: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_tools = !crate::tools_model::ToolsModel::global(cx)
            .read(cx)
            .data()
            .is_empty();
        let full = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("format").and_then(|v| v.as_str()).map(str::to_owned))
            .as_deref()
            == Some("yian-full-backup");
        let existing = {
            let model = self.ledger.read(cx);
            (full || model.has_saved_ledger() || has_tools).then(|| model.saved().snapshots().len())
        };
        let Some(snapshots) = existing else {
            self.run_import(name, &text, window, cx);
            return;
        };

        let shell = cx.entity();
        let name = name.to_owned();
        let text = Rc::new(text);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let shell = shell.clone();
            let (name, text) = (name.clone(), text.clone());
            alert
                .title(t!("data.replace.title"))
                .description(t!(
                    "data.replace.description",
                    name = name,
                    snapshots = snapshots
                ))
                .ok_text(t!("data.replace.ok"))
                .cancel_text(t!("common.cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let (shell, name, text) = (shell.clone(), name.clone(), text.clone());
                    // 等确认框关闭后再继续，免得结果对话框被一起关掉。
                    window.defer(cx, move |window, cx| {
                        shell.update(cx, |shell, cx| shell.run_import(&name, &text, window, cx));
                    });
                    true
                })
        });
    }

    /// 直接导入，不再确认。
    pub fn run_import(
        &mut self,
        name: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 账本和工具数据在一个事务里替换：任何一边不合格或写不进去，都不动本机数据。
        let result = self.ledger.update(cx, |model, cx| model.import(text, cx));
        match result {
            Ok(summary) => {
                crate::tools_model::ToolsModel::global(cx)
                    .update(cx, |model, cx| model.reloaded(cx));
                if summary.full {
                    self.preferences.update(cx, |model, cx| model.reload(cx));
                    crate::notices_model::NoticesModel::global(cx)
                        .update(cx, |model, cx| model.reload(cx));
                    crate::market_service::MarketService::global(cx)
                        .update(cx, |model, cx| model.reload(cx));
                    self.ledger
                        .update(cx, |model, cx| model.finish_full_import(cx));
                } else {
                    // 通知是派生记录：换了数据，历史从此重新累积。
                    crate::notices_model::NoticesModel::global(cx)
                        .update(cx, |notices, cx| notices.clear(cx));
                    // 备份里带了关注列表就换成它的；旧备份没有，保留本机的。
                    if let Some(watchlist) = summary.watchlist.clone() {
                        let saved = self.preferences.update(cx, |preferences, cx| {
                            preferences.replace_watchlist(watchlist, cx)
                        });
                        if let Err(error) = saved {
                            window.push_notification(
                                Notification::warning(t!(
                                    "data.import.watchlist_failed",
                                    error = error
                                )),
                                cx,
                            );
                        }
                        self.refresh_market(false, cx);
                    }
                }
                window.push_notification(
                    Notification::success(t!(
                        "data.import.done",
                        name = name,
                        accounts = summary.accounts,
                        snapshots = summary.snapshots
                    )),
                    cx,
                );
            }
            Err(ImportError::Invalid(error)) => {
                show_problem(
                    window,
                    cx,
                    t!("data.import.failed", name = name).to_string(),
                    describe(&error),
                );
            }
            Err(ImportError::InvalidTools(reason)) => {
                show_problem(
                    window,
                    cx,
                    t!("data.import.failed", name = name).to_string(),
                    reason,
                );
            }
            Err(ImportError::Storage(reason)) => {
                show_problem(window, cx, t!("data.save_failed").to_string(), reason);
            }
        }
    }

    pub fn export_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(reason) = self.ledger.read(cx).export_full() {
            return show_problem(window, cx, t!("data.export.nothing").to_string(), reason);
        }
        let shell = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let shell = shell.clone();
            dialog
                .title(t!("data.export.title"))
                .description(t!("data.export.description"))
                .show_cancel(true)
                .cancel_text(t!("common.cancel"))
                .ok_text(t!("data.export.ok"))
                .on_ok(move |_, window, cx| {
                    let shell = shell.clone();
                    window.defer(cx, move |window, cx| {
                        shell
                            .update(cx, |this, cx| this.write_backup(window, cx))
                            .ok();
                    });
                    true
                })
        });
    }

    /// 导出全部持久化数据；演示数据和未保存的编辑不在数据库里。
    pub fn backup_json(&self, cx: &gpui_kit::App) -> Option<String> {
        self.ledger.read(cx).export_full().ok()
    }

    fn write_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let json = match self.ledger.read(cx).export_full() {
            Ok(json) => json,
            Err(reason) => {
                show_problem(window, cx, t!("data.export.nothing").to_string(), reason);
                return;
            }
        };
        let directory = dirs_home().unwrap_or_else(|| Path::new(".").to_owned());
        let suggested = format!("yian-backup-{}.json", chrono::Local::now().format("%Y%m%d"));
        let chosen = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, json);
            this.update_in(cx, |this, window, cx| match written {
                Ok(()) => {
                    this.ledger.read(cx).record_export();
                    window.push_notification(
                        Notification::success(t!("data.export.done", file = file_name(&path))),
                        cx,
                    );
                }
                Err(error) => show_problem(
                    window,
                    cx,
                    t!("data.export.failed").to_string(),
                    error.to_string(),
                ),
            })
            .ok();
        })
        .detach();
    }

    /// 清空本机账本和工具数据，先确认。
    pub fn confirm_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshots = {
            let model = self.ledger.read(cx);
            if !model.has_saved_data() {
                return;
            }
            model.saved().snapshots().len()
        };
        let shell = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let shell = shell.clone();
            alert
                .title(t!("data.clear.title"))
                .description(t!("data.clear.description", snapshots = snapshots))
                .ok_text(t!("data.clear.ok"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(t!("common.cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let shell = shell.clone();
                    window.defer(cx, move |window, cx| {
                        let result = shell.update(cx, |shell, cx| {
                            shell.ledger.update(cx, |model, cx| model.clear(cx))
                        });
                        if result.is_ok() {
                            crate::tools_model::ToolsModel::global(cx)
                                .update(cx, |model, cx| model.reloaded(cx));
                            crate::notices_model::NoticesModel::global(cx)
                                .update(cx, |notices, cx| notices.clear(cx));
                        }
                        if let Err(reason) = result {
                            show_problem(window, cx, t!("data.clear.failed").to_string(), reason);
                        }
                    });
                    true
                })
        });
    }
}

pub(crate) fn show_problem(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    title: String,
    body: String,
) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(title.clone())
            .description(body.clone())
            .ok_text(t!("common.ok"))
            .show_cancel(false)
    });
}

/// 列出前几个问题，其余只给个数。
fn describe(error: &ValidationError) -> String {
    let issues = error.issues();
    let mut lines: Vec<String> = issues
        .iter()
        .take(MAX_LISTED_ISSUES)
        .map(ToString::to_string)
        .collect();
    if issues.len() > MAX_LISTED_ISSUES {
        lines.push(t!("data.issues.more", count = issues.len() - MAX_LISTED_ISSUES).to_string());
    }
    lines.join("\n")
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub(crate) fn dirs_home() -> Option<std::path::PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(Into::into)
}
