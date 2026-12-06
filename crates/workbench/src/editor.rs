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
use ledger::{Account, AccountKind, Draft, Fiat, FormKind, Holding, HoldingForm, Issue, Region};

use crate::data_flow::show_problem;
use crate::navigation::Destination;
use crate::shell::Shell;

/// 编辑器里的一行持仓。
pub(crate) struct Row {
    /// 在草稿里的序号。表单还没填到合法时为 `None`，此时草稿里没有这一项。
    pub index: Option<usize>,
    pub form: HoldingForm,
    pub inputs: Vec<FieldInput>,
    pub error: Option<String>,
}

/// 一个字段的控件：文本框，或者日期字段用的日期控件。
pub(crate) enum FieldInput {
    Text(Entity<InputState>),
    Date(Entity<DatePickerState>),
}

impl FieldInput {
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Text(input) => input.read(cx).focus_handle(cx),
            Self::Date(state) => state.read(cx).focus_handle(cx),
        }
    }
}

/// 正在填写的新账户。
pub(crate) struct NewAccount {
    pub name: Entity<InputState>,
    pub kind: usize,
    pub region: usize,
    pub error: Option<String>,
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
    pub adding: Option<NewAccount>,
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
            adding: None,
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
        editor.adding = None;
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
        // 光标落在第一个输入框上，不碰鼠标也能直接改数。
        let first = rows
            .first()
            .and_then(|row| row.inputs.first())
            .map(|input| input.focus_handle(cx));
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
        let mut inputs = Vec::new();
        let mut subscriptions = Vec::new();
        let hidden = self.preferences.read(cx).amounts_hidden();
        for (field, text) in form.texts().iter().enumerate() {
            if form.kind().is_date(field) {
                let state = crate::ui::date::date_state(window, cx, text.trim().parse().ok());
                subscriptions.push(cx.subscribe(
                    &state,
                    move |this, state, _: &DatePickerEvent, cx| {
                        let text = crate::ui::date::picked_date(state.read(cx))
                            .map(|date| date.to_string())
                            .unwrap_or_default();
                        this.on_row_text(row_index, field, &text, cx);
                    },
                ));
                inputs.push(FieldInput::Date(state));
                continue;
            }
            let masked = hidden && amount_field(form.kind(), field);
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(text.clone())
                    .masked(masked)
            });
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| match event {
                    InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        this.on_row_text(row_index, field, &text, cx);
                    }
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } => this.mark_reviewed(window, cx),
                    _ => {}
                },
            ));
            inputs.push(FieldInput::Text(input));
        }
        (
            Row {
                index,
                form,
                inputs,
                error: None,
            },
            subscriptions,
        )
    }

    fn on_row_text(&mut self, row: usize, field: usize, text: &str, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(row) = editor.rows.get_mut(row)
        {
            row.form.set_text(field, text);
        }
        self.apply_row(row, cx);
    }

    pub fn set_row_choice(&mut self, row: usize, choice: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(row) = editor.rows.get_mut(row)
        {
            row.form.set_choice(choice);
        }
        self.apply_row(row, cx);
    }

    pub(crate) fn set_row_crypto_cost_currency(
        &mut self,
        row_index: usize,
        choice: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor
            && let Some(row) = editor.rows.get_mut(row_index)
            && let Some(&currency) = Fiat::ALL.get(choice)
        {
            row.form.set_crypto_cost_currency(currency);
            self.apply_row(row_index, cx);
        }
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

    /// 给当前账户加一行空白持仓。
    pub fn add_editor_row(&mut self, kind: FormKind, window: &mut Window, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let Some(editor) = &self.editor else { return };
        let row_index = editor.rows.len();
        let (row, subscriptions) =
            self.make_row(row_index, None, HoldingForm::blank(kind, today), window, cx);
        if let Some(editor) = &mut self.editor {
            editor.rows.push(row);
            editor.row_subscriptions.extend(subscriptions);
        }
        // 币种、币种类这样不需要再填别的字段的行，默认值就合法，立刻进草稿。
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
                for (field, input) in row.inputs.iter().enumerate() {
                    if let FieldInput::Text(input) = input
                        && amount_field(row.form.kind(), field)
                    {
                        input.update(cx, |state, cx| state.set_masked(hidden, window, cx));
                    }
                }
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
                if let Some(input) = self
                    .editor
                    .as_ref()
                    .and_then(|editor| {
                        editor
                            .rows
                            .iter()
                            .find(|row| row.index == Some(position_ix))
                    })
                    .and_then(|row| row.inputs.first())
                {
                    input.focus_handle(cx).focus(window, cx);
                }
                return;
            }
        }
        if let Some(editor) = &self.editor {
            if let Some(field) = editor
                .rows
                .iter()
                .find(|row| row.error.is_some())
                .and_then(|row| row.inputs.first())
            {
                field.focus_handle(cx).focus(window, cx);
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

    pub fn begin_new_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t!("editor.account_name")));
        if let Some(editor) = &mut self.editor {
            editor.adding = Some(NewAccount {
                name,
                kind: 0,
                region: 0,
                error: None,
            });
            cx.notify();
        }
    }

    pub fn cancel_new_account(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.adding = None;
            cx.notify();
        }
    }

    pub fn set_new_account_kind(&mut self, kind: usize, cx: &mut Context<Self>) {
        if let Some(adding) = self
            .editor
            .as_mut()
            .and_then(|editor| editor.adding.as_mut())
        {
            adding.kind = kind;
            cx.notify();
        }
    }

    pub fn set_new_account_region(&mut self, region: usize, cx: &mut Context<Self>) {
        if let Some(adding) = self
            .editor
            .as_mut()
            .and_then(|editor| editor.adding.as_mut())
        {
            adding.region = region;
            cx.notify();
        }
    }

    pub fn confirm_new_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some(adding) = &mut editor.adding else {
            return;
        };
        let name = adding.name.read(cx).value().to_string();
        let account = Account::new(
            name.trim(),
            AccountKind::ALL[adding.kind],
            REGIONS[adding.region],
        );
        match editor.draft.add_account(account) {
            Ok(()) => {
                editor.adding = None;
                let name = name.trim().to_owned();
                self.select_editor_account(&name, window, cx);
            }
            Err(reason) => {
                adding.error = Some(reason);
                cx.notify();
            }
        }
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

fn amount_field(kind: FormKind, field: usize) -> bool {
    match kind {
        FormKind::Fiat | FormKind::Crypto | FormKind::Gold => true,
        FormKind::GoldBar | FormKind::Stock => field > 0,
        FormKind::Fund => matches!(field, 2 | 3 | 5),
        FormKind::TermDeposit => matches!(field, 1 | 4),
    }
}

/// 记录的是已经持有的资产，日期不能晚于今天。
fn future_date_error(date: NaiveDate) -> Option<String> {
    (date > Local::now().date_naive()).then(|| t!("editor.future_date").to_string())
}
