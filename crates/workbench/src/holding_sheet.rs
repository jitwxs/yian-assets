//! 记录编辑器里一项持仓的详情抽屉：表格里只改数量，名称、币种、日期、成本等在这里改。
//!
//! 抽屉里的改动在点「完成」时才写回编辑器，取消就什么都不变。

use std::rc::Rc;

use gpui_kit::{App, WeakEntity, Window};
use ledger::{Crypto, Fiat, FormKind, Holding, HoldingForm};
use rust_i18n::t;

use crate::editor::SheetTarget;
use crate::shell::Shell;
use crate::tools::common::{Field, Form, FormSpec};

const CHOICE: &str = "choice";
const COST_CURRENCY: &str = "cost_currency";

/// 字段在表单里的键，也用作元素 id 的后缀：`form.unit_cost` → `unit_cost`。
fn key(kind: FormKind, field: usize) -> &'static str {
    let full = kind.keys()[field];
    full.strip_prefix("form.").unwrap_or(full)
}

/// 会显示金额、数量的字段：隐私模式下遮挡。
fn is_amount(kind: FormKind, field: usize) -> bool {
    match kind {
        FormKind::Fiat | FormKind::Crypto | FormKind::Gold => true,
        FormKind::GoldBar | FormKind::Stock => field > 0,
        FormKind::Fund => matches!(field, 2 | 3 | 5),
        FormKind::TermDeposit => matches!(field, 1 | 4),
    }
}

pub(crate) fn spec(
    shell: WeakEntity<Shell>,
    target: SheetTarget,
    base: HoldingForm,
    hidden: bool,
    window: &mut Window,
    cx: &mut App,
) -> FormSpec {
    let kind = base.kind();
    let mut fields = Vec::new();
    if let Some((label, options)) = kind.choice() {
        fields.push(Field::select(CHOICE, label, options, base.choice_index()));
    }
    for (field, (label, text)) in kind.labels().into_iter().zip(base.texts()).enumerate() {
        let label = if kind.is_optional(field) {
            t!("editor.optional", field = label).into_owned()
        } else {
            label.into_owned()
        };
        let key = key(kind, field);
        let control = if kind.is_date(field) {
            Field::date(window, cx, key, label, text.clone())
        } else if is_amount(kind, field) {
            Field::money(window, cx, key, label, text.clone(), hidden)
        } else {
            Field::text(window, cx, key, label, text.clone(), "")
        };
        // 定期的开始日和到期日并排。
        let paired = kind == FormKind::TermDeposit && matches!(field, 2 | 3);
        fields.push(if paired { control.half() } else { control });
        if kind == FormKind::Crypto && field == 1 {
            let selected = Fiat::ALL
                .iter()
                .position(|&currency| currency == base.crypto_cost_currency())
                .unwrap_or(0);
            fields.push(Field::select(
                COST_CURRENCY,
                t!("editor.cost_currency"),
                Fiat::ALL.iter().map(|currency| currency.code()),
                selected,
            ));
        }
    }

    let title = match target {
        SheetTarget::Row(_) => base
            .to_holding()
            .map(|holding| crate::snapshots::holding_name(&holding))
            .unwrap_or_else(|_| kind.title().into_owned()),
        SheetTarget::New(kind) => t!("editor.add_holding", kind = kind.title()).into_owned(),
    };
    let submit_label = match target {
        SheetTarget::Row(_) => t!("editor.sheet.done"),
        SheetTarget::New(_) => t!("common.add"),
    };
    let preview_base = base.clone();
    FormSpec {
        id: "holding",
        title,
        submit_label: submit_label.into(),
        form: Form::new(fields),
        submit: Rc::new(move |form, window, cx| {
            let edited = read(&base, form, cx);
            edited.to_holding()?;
            shell
                .update(cx, |shell, cx| {
                    shell.commit_holding(target, edited, window, cx)
                })
                .ok();
            Ok(())
        }),
        preview: Some(Rc::new(move |form, cx| {
            let Ok(Holding::TermDeposit(deposit)) = read(&preview_base, form, cx).to_holding()
            else {
                return None;
            };
            let interest = crate::ui::money(deposit.expected_return()?, deposit.currency(), hidden);
            Some(t!("editor.term_interest", interest = interest).into_owned())
        })),
        dialog: false,
    }
}

/// 抽屉里的内容写回一份持仓表单。
fn read(base: &HoldingForm, form: &Form, cx: &App) -> HoldingForm {
    let kind = base.kind();
    let mut edited = base.clone();
    if kind.choice().is_some() {
        edited.set_choice(form.choice(CHOICE));
    }
    for field in 0..kind.keys().len() {
        edited.set_text(field, form.text(key(kind, field), cx));
    }
    if kind == FormKind::Crypto
        && let Some(&currency) = Fiat::ALL.get(form.choice(COST_CURRENCY))
    {
        edited.set_crypto_cost_currency(currency);
    }
    edited
}

/// 表格里数量后面的单位：币种代码、克、股、份。
pub(crate) fn unit(form: &HoldingForm) -> String {
    let fiat = || {
        Fiat::ALL
            .get(form.choice_index())
            .map_or_else(String::new, |currency| currency.code().to_owned())
    };
    match form.kind() {
        FormKind::Fiat | FormKind::TermDeposit => fiat(),
        FormKind::Crypto => Crypto::ALL
            .get(form.choice_index())
            .map_or_else(String::new, |asset| asset.code().to_owned()),
        FormKind::Gold | FormKind::GoldBar => t!("editor.unit.grams").into_owned(),
        FormKind::Stock => t!("editor.unit.shares").into_owned(),
        FormKind::Fund => t!("editor.unit.fund_units").into_owned(),
    }
}
