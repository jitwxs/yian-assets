//! 记录编辑器的状态与操作。渲染在 `snapshots.rs`。

use rust_i18n::t;
use std::collections::HashSet;

use chrono::{Local, NaiveDate};
use gpui_kit::component::date_picker::{DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{WindowExt as _, button::ButtonVariant, notification::Notification};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Subscription, Window,
};
use ledger::{Account, AccountKind, Draft, FormKind, Holding, HoldingForm, Issue, Region};

use crate::data_flow::show_problem;
use crate::navigation::Destination;
use crate::shell::Shell;

/// 编辑器里的一行持仓。表格里只直接改数量（`input`），其余字段在详情抽屉里改。
pub(crate) struct Row {
    /// 在草稿里的序号。数量写不合法时，草稿保持最后一次合法的值。
    pub index: Option<usize>,
    pub form: HoldingForm,
    pub input: Entity<InputState>,
    pub error: Option<String>,
}

impl Row {
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

/// 每种持仓在表格里直接改的那个字段：金额、数量、克数、份额或本金。
pub(crate) fn primary_field(kind: FormKind) -> usize {
    match kind {
        FormKind::Fiat | FormKind::Crypto | FormKind::Gold => 0,
        FormKind::GoldBar | FormKind::Stock | FormKind::TermDeposit => 1,
        FormKind::Fund => 2,
    }
}

/// 详情抽屉编辑的对象：表格里已有的一行，或者要新加的一种持仓。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SheetTarget {
    Row(usize),
    New(FormKind),
}

pub(crate) struct Editor {
    pub draft: Draft,
    pub account: Option<String>,
    pub reviewed: HashSet<String>,
    /// 试过保存之后才显示错误。
    pub show_errors: bool,
    pub issues: Vec<Issue>,
    pub rows: Vec<Row>,
    pub date_picker: Entity<DatePickerState>,
    pub date_error: Option<String>,
    /// 来自 AI 导入的说明，以及没能转换、需要手动处理的原文。
    pub import_notes: Vec<String>,
    pub notes_open: bool,
    pub import_unresolved: Vec<String>,
    _subscriptions: Vec<Subscription>,
    row_subscriptions: Vec<Subscription>,
}

/// 账户类型能新增哪几种持仓。
pub(crate) fn addable(kind: AccountKind) -> &'static [FormKind] {
    match kind {
        AccountKind::Bank => &[FormKind::Fiat, FormKind::TermDeposit, FormKind::Fund],
        AccountKind::MobilePayment | AccountKind::ProvidentFund => &[FormKind::Fiat],
        AccountKind::Exchange => &[
            FormKind::Fiat,
            FormKind::Crypto,
            FormKind::Stock,
            FormKind::Fund,
        ],
        AccountKind::Gold => &[FormKind::Gold, FormKind::GoldBar],
    }
}

pub(crate) const REGIONS: [Region; 3] = Region::ALL;

impl Editor {
    pub fn is_changed(&self, account: &str) -> bool {
        let now: Vec<&Holding> = self
            .draft
            .holdings_of(account)
            .map(|(_, holding)| holding)
            .collect();
        now != self.draft.base_holdings_of(account)
    }

    pub fn reviewed_count(&self) -> usize {
        self.draft
            .accounts()
            .iter()
            .filter(|account| self.reviewed.contains(account.name()))
            .count()
    }

    /// 当前账户里还有没改对的行。
    pub fn has_row_errors(&self) -> bool {
        self.rows.iter().any(|row| row.error.is_some())
    }

    /// 草稿里第 `index` 项有没有校验问题。
    pub fn has_issue(&self, index: usize) -> bool {
        self.issues
            .iter()
            .any(|issue| Draft::position_index(issue.path()) == Some(index))
    }

    pub fn account(&self) -> Option<&Account> {
        let name = self.account.as_deref()?;
        self.draft
            .accounts()
            .iter()
            .find(|account| account.name() == name)
    }
}

impl Shell {
    pub fn is_editing(&self) -> bool {
        self.editor.is_some()
    }

    /// 编辑器里有没有没保存的改动。
    pub fn has_unsaved_snapshot(&self) -> bool {
        self.editor.as_ref().is_some_and(|editor| {
            editor.draft.is_dirty() || editor.has_row_errors() || editor.date_error.is_some()
        })
    }

    /// 新建记录：先切到记录页再打开编辑器。
    pub fn new_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_editing() {
            self.open_editor(None, window, cx);
        }
    }

    /// 新建一期（`None`）或编辑已有的一期。账本里没有记录时什么也不做。
    pub fn open_editor(
        &mut self,
        date: Option<NaiveDate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ledger = self.ledger.read(cx).ledger();
        let draft = match date {
            Some(date) => Draft::edit(ledger, date),
            None => {
                let date = Local::now().date_naive();
                Some(Draft::from_latest(ledger, date).unwrap_or_else(|| {
                    Draft::from_import(
                        ledger,
                        &ledger::ai::Imported {
                            date,
                            new_accounts: Vec::new(),
                            positions: Vec::new(),
                            notes: Vec::new(),
                            unresolved: Vec::new(),
                        },
                    )
                }))
            }
        };
        let Some(draft) = draft else { return };
        self.open_editor_with(draft, window, cx);
    }

    /// 用导入的结果打开新建记录编辑器，并把 AI 的说明和没能转换的内容留在编辑器顶部。
    pub fn open_imported_snapshot(
        &mut self,
        imported: ledger::ai::Imported,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = Draft::from_import(self.ledger.read(cx).ledger(), &imported);
        self.open_editor_with(draft, window, cx);
        if let Some(editor) = &mut self.editor {
            editor.import_notes = imported.notes;
            editor.import_unresolved = imported.unresolved;
        }
        cx.notify();
    }

    fn open_editor_with(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let date_picker = crate::ui::date::date_state_until(
            window,
            cx,
            Some(draft.date()),
            Local::now().date_naive(),
        );
        let date_subscription =
            cx.subscribe(&date_picker, |this, picker, _: &DatePickerEvent, cx| {
                if let Some(date) = crate::ui::date::picked_date(picker.read(cx)) {
                    this.on_date(date, cx);
                }
            });
        let first = draft
            .accounts()
            .first()
            .map(|account| account.name().to_owned());
        self.editor = Some(crate::editor::Editor {
            draft,
            account: None,
            reviewed: HashSet::new(),
            show_errors: false,
            issues: Vec::new(),
            rows: Vec::new(),
            date_picker,
            date_error: None,
            import_notes: Vec::new(),
            notes_open: false,
            import_unresolved: Vec::new(),
            _subscriptions: vec![date_subscription],
            row_subscriptions: Vec::new(),
        });
        self.show(Destination::Records, cx);
        if let Some(first) = first {
            self.select_editor_account(&first, window, cx);
        }
        cx.notify();
    }

    /// 直接设置草稿日期（测试用，界面里走日期输入框）。
    #[doc(hidden)]
    pub fn set_draft_date(&mut self, date: NaiveDate) {
        if let Some(editor) = &mut self.editor {
            editor.draft.set_date(date);
        }
    }

    fn on_date(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.draft.set_date(date);
        editor.date_error = future_date_error(date);
        cx.notify();
    }

    /// 切到另一个账户的录入区。当前账户里写不合法的行会被丢掉，草稿保持最后一次合法的值。
    pub fn select_editor_account(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.account = Some(name.to_owned());
        self.rebuild_rows(window, cx);
    }

    fn rebuild_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let Some(name) = editor.account.clone() else {
            return;
        };
        let holdings: Vec<(usize, HoldingForm)> = editor
            .draft
            .holdings_of(&name)
            .map(|(index, holding)| (index, HoldingForm::from_holding(holding)))
            .collect();

        let mut rows = Vec::new();
        let mut subscriptions = Vec::new();
        for (row_index, (index, form)) in holdings.into_iter().enumerate() {
            let (row, mut subs) = self.make_row(row_index, Some(index), form, window, cx);
            rows.push(row);
            subscriptions.append(&mut subs);
        }
        // 光标落在第一行的数量上，不碰鼠标也能直接改数。
        let first = rows.first().map(|row| row.focus_handle(cx));
        if let Some(editor) = &mut self.editor {
            editor.rows = rows;
            editor.row_subscriptions = subscriptions;
        }
        if let Some(handle) = first {
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn make_row(
        &mut self,
        row_index: usize,
        index: Option<usize>,
        form: HoldingForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Row, Vec<Subscription>) {
        let hidden = self.preferences.read(cx).amounts_hidden();
        let text = form.texts()[primary_field(form.kind())].clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(text)
                .masked(hidden)
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event, window, cx| match event {
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    this.on_row_text(row_index, &text, cx);
                }
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } => this.mark_reviewed(window, cx),
                _ => {}
            },
        );
        (
            Row {
                index,
                form,
                input,
                error: None,
            },
            vec![subscription],
        )
    }

    fn on_row_text(&mut self, row: usize, text: &str, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(row) = editor.rows.get_mut(row)
        {
            let field = primary_field(row.form.kind());
            if row.form.texts()[field] == text {
                return;
            }
            row.form.set_text(field, text);
        }
        self.apply_row(row, cx);
    }

    /// 把一行的表单写回草稿。写不合法就记下原因，草稿保持原样。
    fn apply_row(&mut self, row_index: usize, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let account = editor.account.clone().unwrap_or_default();
        let Some(row) = editor.rows.get_mut(row_index) else {
            return;
        };
        editor.reviewed.remove(&account);
        match row.form.to_holding() {
            Ok(holding) => {
                row.error = None;
                match row.index {
                    Some(index) => editor.draft.set_holding(index, holding),
                    None => row.index = Some(editor.draft.add_holding(&account, holding)),
                }
            }
            Err(reason) => row.error = Some(reason),
        }
        cx.notify();
    }

    /// 打开详情抽屉：改已有的一行，或者新加一种持仓。
    pub(crate) fn open_holding_sheet(
        &mut self,
        target: SheetTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.editor else { return };
        let form = match target {
            SheetTarget::Row(row) => match editor.rows.get(row) {
                Some(row) => row.form.clone(),
                None => return,
            },
            SheetTarget::New(kind) => HoldingForm::blank(kind, Local::now().date_naive()),
        };
        let hidden = self.preferences.read(cx).amounts_hidden();
        let spec = crate::holding_sheet::spec(cx.weak_entity(), target, form, hidden, window, cx);
        crate::tools::common::open_form(spec, window, cx);
    }

    /// 详情抽屉提交：表单已经通过校验。
    pub(crate) fn commit_holding(
        &mut self,
        target: SheetTarget,
        form: HoldingForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let row_index = match target {
            SheetTarget::Row(row_index) => {
                let Some(row) = editor.rows.get_mut(row_index) else {
                    return;
                };
                let text = form.texts()[primary_field(form.kind())].clone();
                row.form = form;
                row.input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
                row_index
            }
            SheetTarget::New(_) => {
                let row_index = editor.rows.len();
                let (row, subscriptions) = self.make_row(row_index, None, form, window, cx);
                let focus = row.focus_handle(cx);
                if let Some(editor) = &mut self.editor {
                    editor.rows.push(row);
                    editor.row_subscriptions.extend(subscriptions);
                }
                window.defer(cx, move |window, cx| focus.focus(window, cx));
                row_index
            }
        };
        self.apply_row(row_index, cx);
    }

    pub fn remove_editor_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some(removed) = editor.rows.get(row) else {
            return;
        };
        if let Some(index) = removed.index {
            editor.draft.remove_holding(index);
        }
        self.rebuild_rows(window, cx);
    }

    pub(crate) fn restore_editor_holding(
        &mut self,
        holding: Holding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor
            && let Some(account) = &editor.account
        {
            editor.draft.add_holding(account, holding);
            editor.reviewed.remove(account);
            self.rebuild_rows(window, cx);
        }
    }

    pub(crate) fn editor_privacy_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hidden = self.preferences.read(cx).amounts_hidden();
        if let Some(editor) = &self.editor {
            for row in &editor.rows {
                row.input
                    .update(cx, |state, cx| state.set_masked(hidden, window, cx));
            }
        }
    }

    pub(crate) fn focus_editor_issue(
        &mut self,
        issue: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(position_ix) = issue.and_then(|ix| {
            let editor = self.editor.as_ref()?;
            Draft::position_index(editor.issues.get(ix)?.path())
        }) {
            let account = self
                .editor
                .as_ref()
                .and_then(|editor| editor.draft.position(position_ix))
                .map(|position| position.account().to_owned());
            if let Some(account) = account {
                self.select_editor_account(&account, window, cx);
                if let Some(row) = self.editor.as_ref().and_then(|editor| {
                    editor
                        .rows
                        .iter()
                        .find(|row| row.index == Some(position_ix))
                }) {
                    row.focus_handle(cx).focus(window, cx);
                }
                return;
            }
        }
        if let Some(editor) = &self.editor {
            if let Some(row) = editor.rows.iter().find(|row| row.error.is_some()) {
                row.focus_handle(cx).focus(window, cx);
            } else {
                editor
                    .date_picker
                    .read(cx)
                    .focus_handle(cx)
                    .focus(window, cx);
            }
        }
    }

    /// 标记当前账户已核对，并跳到下一个。
    pub fn mark_reviewed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        if editor.has_row_errors() {
            editor.show_errors = true;
            cx.notify();
            return;
        }
        if let Some(name) = editor.account.clone() {
            editor.reviewed.insert(name);
        }
        self.step_editor_account(1, window, cx);
    }

    pub fn step_editor_account(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.editor else { return };
        let accounts = editor.draft.accounts();
        let Some(position) = accounts
            .iter()
            .position(|account| Some(account.name()) == editor.account.as_deref())
        else {
            return;
        };
        let next = (position as isize + delta).clamp(0, accounts.len() as isize - 1) as usize;
        let name = accounts[next].name().to_owned();
        self.select_editor_account(&name, window, cx);
    }

    /// 新增账户：小对话框里填名称、类型和地区。
    pub fn open_new_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::tools::common::{Field, Form, FormSpec, open_form};
        let shell = cx.weak_entity();
        let fields = vec![
            Field::text(
                window,
                cx,
                "name",
                t!("editor.account_name"),
                "",
                t!("editor.account_name_placeholder"),
            ),
            Field::select(
                "kind",
                t!("editor.account_kind"),
                AccountKind::ALL
                    .iter()
                    .map(|kind| kind.label().into_owned()),
                0,
            ),
            Field::select(
                "region",
                t!("editor.account_region"),
                REGIONS.iter().map(|region| region.label().into_owned()),
                0,
            ),
        ];
        let spec = FormSpec {
            id: "new-account",
            title: t!("editor.new_account_title").into_owned(),
            submit_label: t!("common.add").into(),
            form: Form::new(fields),
            submit: std::rc::Rc::new(move |form, window, cx| {
                let account = Account::new(
                    form.text("name", cx),
                    AccountKind::ALL[form.choice("kind")],
                    REGIONS[form.choice("region")],
                );
                shell
                    .update(cx, |shell, cx| {
                        shell.add_editor_account(account, window, cx)
                    })
                    .unwrap_or(Ok(()))
            }),
            preview: None,
            dialog: true,
        };
        open_form(spec, window, cx);
    }

    /// 把新账户加进草稿并切过去。名称重复之类的问题原样返回给表单显示。
    pub fn add_editor_account(
        &mut self,
        account: Account,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(editor) = &mut self.editor else {
            return Ok(());
        };
        let name = account.name().to_owned();
        editor.draft.add_account(account)?;
        self.select_editor_account(&name, window, cx);
        Ok(())
    }

    /// 保存。没通过校验时不保存，显示全部问题。
    pub fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.show_errors = true;
        // AI 录入带来的日期不经过输入框，这里再查一次。
        if editor.date_error.is_none() {
            editor.date_error = future_date_error(editor.draft.date());
        }
        if editor.has_row_errors() || editor.date_error.is_some() {
            cx.notify();
            return;
        }
        let built = editor.draft.build(self.ledger.read(cx).ledger());
        let new = match built {
            Ok(new) => new,
            Err(error) => {
                if let Some(editor) = &mut self.editor {
                    editor.issues = error.issues().to_vec();
                }
                cx.notify();
                return;
            }
        };
        let date = new
            .snapshots()
            .iter()
            .map(|snapshot| snapshot.date())
            .find(|date| Some(*date) == self.editor.as_ref().map(|editor| editor.draft.date()))
            .unwrap_or_default();
        let result = self.ledger.update(cx, |model, cx| model.save(new, cx));
        match result {
            Ok(()) => {
                self.editor = None;
                self.focus_handle(cx).focus(window, cx);
                window
                    .push_notification(Notification::success(t!("editor.saved", date = date)), cx);
                cx.notify();
            }
            Err(reason) => show_problem(window, cx, t!("editor.save_failed").to_string(), reason),
        }
    }

    /// 离开编辑器。有没保存的改动时先确认。
    pub fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.guard_unsaved(window, cx, |this, window, cx| {
            this.editor = None;
            this.focus_handle(cx).focus(window, cx);
            cx.notify();
        });
    }

    /// 切换页面。编辑器里有没保存的改动时先确认。
    pub fn navigate(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if destination == self.destination {
            return;
        }
        self.guard_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            this.show(destination, cx);
            this.focus_handle(cx).focus(window, cx);
            if destination == Destination::Assets
                && this.ledger.read(cx).ledger().latest().is_some()
            {
                let shell = cx.weak_entity();
                window.on_next_frame(move |window, cx| {
                    shell
                        .update(cx, |this, cx| {
                            if this.destination == Destination::Assets {
                                this.assets.focus(window, cx);
                            }
                        })
                        .ok();
                });
            }
        });
    }

    /// 没有未保存的改动就直接执行 `proceed`，否则先问。
    pub(crate) fn guard_unsaved(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        proceed: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) {
        if !self.has_unsaved_snapshot() {
            proceed(self, window, cx);
            return;
        }
        let date = self
            .editor
            .as_ref()
            .map(|editor| editor.draft.date())
            .unwrap_or_default();
        let shell = cx.entity();
        let proceed = std::rc::Rc::new(proceed);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let shell = shell.clone();
            let proceed = proceed.clone();
            alert
                .title(t!("editor.discard.title", date = date))
                .description(t!("editor.discard.description"))
                .ok_text(t!("editor.discard.ok"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(t!("editor.discard.cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let shell = shell.clone();
                    let proceed = proceed.clone();
                    window.defer(cx, move |window, cx| {
                        shell.update(cx, |shell, cx| proceed(shell, window, cx));
                    });
                    true
                })
        });
    }

    /// 删除一期记录，先确认。
    pub fn confirm_delete_snapshot(
        &mut self,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let shell = shell.clone();
            alert
                .title(t!("editor.delete.title", date = date))
                .description(t!("editor.delete.description"))
                .ok_text(t!("common.delete"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(t!("common.cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let shell = shell.clone();
                    window.defer(cx, move |window, cx| {
                        let result = shell.update(cx, |shell, cx| {
                            let current = shell.ledger.read(cx).ledger().clone();
                            let smaller = ledger::without_snapshot(&current, date)?;
                            shell.ledger.update(cx, |model, cx| model.save(smaller, cx))
                        });
                        if let Err(reason) = result {
                            show_problem(
                                window,
                                cx,
                                t!("editor.delete_failed").to_string(),
                                reason,
                            );
                        }
                    });
                    true
                })
        });
    }
}

/// 记录的是已经持有的资产，日期不能晚于今天。
fn future_date_error(date: NaiveDate) -> Option<String> {
    (date > Local::now().date_naive()).then(|| t!("editor.future_date").to_string())
}
