//! 命令面板：⌘K 打开，搜索命令、页面、账户和股票代码。

use rust_i18n::t;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::{AppContext as _, Context, ParentElement as _, Window, px};
use ledger::Holding;

use crate::navigation::Destination;
use crate::shell::Shell;

/// 面板里的一项要做什么。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    NewSnapshot,
    SaveSnapshot,
    TogglePrivacy,
    ExportBackup,
    ImportBackup,
    ExportPoster,
    AiImport,
    RefreshMarket,
    CycleAppearance,
    Show(Destination),
    Account(String),
    Stock(String),
}

/// 主修饰键的写法，用在提示里。
fn hint(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// 命令和它的快捷键，中间用全角空格隔开。
fn command(label: std::borrow::Cow<'static, str>, key: &str) -> String {
    format!("{label}\u{3000}{}", hint(key))
}

/// 面板的一个分组：标题，加上（标签，任务）列表。
pub type Group = (gpui_kit::SharedString, Vec<(String, Task)>);

/// 全部分组：命令、页面、账户、股票。
pub fn entries(shell: &Shell, cx: &gpui_kit::App) -> Vec<Group> {
    let ledger = shell.ledger.read(cx).ledger();
    let mut commands = vec![
        (command(t!("palette.new_snapshot"), "N"), Task::NewSnapshot),
        (
            command(t!("palette.toggle_privacy"), "Shift+H"),
            Task::TogglePrivacy,
        ),
        (
            command(t!("palette.refresh_market"), "R"),
            Task::RefreshMarket,
        ),
        (
            command(t!("palette.export_backup"), "Shift+E"),
            Task::ExportBackup,
        ),
        (
            command(t!("palette.import_backup"), "Shift+I"),
            Task::ImportBackup,
        ),
        (t!("palette.ai_import").to_string(), Task::AiImport),
        (t!("palette.export_poster").to_string(), Task::ExportPoster),
        (
            t!("palette.cycle_appearance").to_string(),
            Task::CycleAppearance,
        ),
    ];
    if shell.is_editing() {
        commands.insert(
            1,
            (
                command(t!("palette.save_snapshot"), "S"),
                Task::SaveSnapshot,
            ),
        );
    }

    let pages = Destination::ALL
        .iter()
        .map(|destination| {
            (
                if *destination == Destination::Statement {
                    t!("palette.preview_statement").to_string()
                } else {
                    t!("palette.go_to", page = destination.label()).to_string()
                },
                Task::Show(*destination),
            )
        })
        .collect();

    let accounts = ledger
        .accounts()
        .iter()
        .map(|account| {
            (
                t!("palette.account", name = account.name()).to_string(),
                Task::Account(account.name().to_owned()),
            )
        })
        .collect();

    let mut codes: Vec<String> = ledger
        .latest()
        .map(|snapshot| {
            snapshot
                .positions()
                .iter()
                .filter_map(|position| match position.holding() {
                    Holding::Stock(stock) => Some(stock.symbol().code().to_owned()),
                    Holding::Fund(fund) => Some(fund.code().to_owned()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    codes.sort();
    codes.dedup();
    let stocks = codes
        .into_iter()
        .map(|code| {
            (
                t!("palette.holding", code = code).to_string(),
                Task::Stock(code),
            )
        })
        .collect();

    vec![
        (t!("palette.group.commands").into(), commands),
        (t!("palette.group.pages").into(), pages),
        (t!("palette.group.accounts").into(), accounts),
        (t!("palette.group.holdings").into(), stocks),
    ]
    .into_iter()
    .filter(|(_, items)| !items.is_empty())
    .collect()
}

impl Shell {
    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let groups: Rc<Vec<Group>> = Rc::new(entries(self, cx));
        let state = cx.new(|cx| CommandState::new(window, cx));
        let shell = cx.entity();
        let focus_state = state.clone();

        window.open_dialog(cx, move |dialog, _, _| {
            let groups = groups.clone();
            let confirm_groups = groups.clone();
            let shell = shell.clone();
            let command = Command::new(&state)
                .placeholder(t!("palette.placeholder"))
                .on_confirm(move |path, window, cx| {
                    let Some(task) = confirm_groups
                        .get(path.section)
                        .and_then(|(_, items)| items.get(path.row))
                        .map(|(_, task)| task.clone())
                    else {
                        return;
                    };
                    window.close_dialog(cx);
                    let shell = shell.clone();
                    window.defer(cx, move |window, cx| {
                        shell.update(cx, |shell, cx| shell.run_task(task, window, cx));
                    });
                });
            let command = groups.iter().fold(command, |command, (title, items)| {
                command.group(
                    CommandGroup::new().label(title.clone()).items(
                        items
                            .iter()
                            .map(|(label, _)| CommandItem::new().label(label.clone())),
                    ),
                )
            });
            dialog.w(px(560.)).close_button(false).child(command)
        });
        window.defer(cx, move |window, cx| {
            focus_state.update(cx, |state, cx| state.focus(window, cx));
        });
    }

    pub fn run_task(&mut self, task: Task, window: &mut Window, cx: &mut Context<Self>) {
        match task {
            Task::NewSnapshot => self.new_snapshot(window, cx),
            Task::SaveSnapshot => {
                if self.is_editing() {
                    self.save_editor(window, cx);
                }
            }
            Task::TogglePrivacy => self.toggle_privacy(window, cx),
            Task::ExportBackup => self.export_backup(window, cx),
            Task::ImportBackup => self.import_backup(window, cx),
            Task::ExportPoster => self.export_poster(window, cx),
            Task::AiImport => {
                self.new_snapshot(window, cx);
                self.open_ai_import(window, cx)
            }
            Task::RefreshMarket => self.refresh_market(true, cx),
            Task::CycleAppearance => self.cycle_appearance(cx),
            Task::Show(destination) => self.navigate(destination, window, cx),
            Task::Account(name) => {
                self.show_asset_account(name, window, cx);
            }
            Task::Stock(code) => {
                self.show_asset_quote(&code, window, cx);
            }
        }
    }
}
