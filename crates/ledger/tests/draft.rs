use chrono::NaiveDate;

/// 演示账本按中文建；测试里的断言用中文名字。
fn demo_ledger() -> ledger::Ledger {
    rust_i18n::set_locale("zh-CN");
    ledger::demo::ledger()
}
use ledger::{
    Account, AccountKind, Draft, Fiat, FormKind, Holding, HoldingForm, Region, without_snapshot,
};

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn dec(text: &str) -> rust_decimal::Decimal {
    text.parse().unwrap()
}

#[test]
fn a_new_draft_copies_the_latest_snapshot_and_is_not_dirty() {
    let ledger = demo_ledger();
    let latest = ledger.latest().unwrap();
    let draft = Draft::from_latest(&ledger, day("2099-01-01")).unwrap();
    assert!(!draft.is_dirty());
    assert_eq!(draft.base().unwrap().date(), latest.date());
    assert!(draft.holdings_of(latest.positions()[0].account()).count() > 0);
}

#[test]
fn editing_a_value_makes_the_draft_dirty_and_builds_a_ledger_with_one_more_snapshot() {
    let ledger = demo_ledger();
    let mut draft = Draft::from_latest(&ledger, day("2099-01-01")).unwrap();
    let (index, currency) = ledger
        .latest()
        .unwrap()
        .positions()
        .iter()
        .enumerate()
        .find_map(|(index, position)| match position.holding() {
            Holding::Fiat(balance) => Some((index, balance.currency())),
            _ => None,
        })
        .unwrap();
    draft.set_holding(index, Holding::fiat(currency, dec("1")));
    assert!(draft.is_dirty());
    let built = draft.build(&ledger).unwrap();
    assert_eq!(built.snapshots().len(), ledger.snapshots().len() + 1);
    assert_eq!(built.latest().unwrap().date(), day("2099-01-01"));
}

#[test]
fn editing_an_existing_snapshot_replaces_it_instead_of_duplicating_the_date() {
    let ledger = demo_ledger();
    let date = ledger.snapshots()[1].date();
    let draft = Draft::edit(&ledger, date).unwrap();
    assert_eq!(draft.original(), Some(date));
    assert_eq!(draft.base().unwrap().date(), ledger.snapshots()[0].date());
    let built = draft.build(&ledger).unwrap();
    assert_eq!(built.snapshots().len(), ledger.snapshots().len());
}

#[test]
fn the_first_snapshot_has_no_base() {
    let ledger = demo_ledger();
    let draft = Draft::edit(&ledger, ledger.snapshots()[0].date()).unwrap();
    assert!(draft.base().is_none());
}

#[test]
fn a_date_that_already_has_a_snapshot_is_rejected_with_a_path() {
    rust_i18n::set_locale("zh-CN");
    let ledger = demo_ledger();
    let taken = ledger.latest().unwrap().date();
    let draft = Draft::from_latest(&ledger, taken).unwrap();
    let error = draft.build(&ledger).unwrap_err();
    assert!(
        error
            .issues()
            .iter()
            .any(|issue| issue.message().contains("日期重复"))
    );
}

#[test]
fn issues_point_at_the_draft_position_that_caused_them() {
    let ledger = demo_ledger();
    let mut draft = Draft::from_latest(&ledger, day("2099-01-01")).unwrap();
    let account = ledger
        .accounts()
        .iter()
        .find(|account| account.kind() == AccountKind::Gold)
        .unwrap();
    let index = draft.add_holding(account.name(), Holding::gold(dec("-1")));
    let error = draft.build(&ledger).unwrap_err();
    let hit = error
        .issues()
        .iter()
        .filter_map(|issue| Draft::position_index(issue.path()))
        .collect::<Vec<_>>();
    assert!(hit.contains(&index), "{:?}", error.issues());
}

#[test]
fn holdings_added_to_an_account_stay_next_to_its_other_holdings() {
    let ledger = demo_ledger();
    let mut draft = Draft::from_latest(&ledger, day("2099-01-01")).unwrap();
    let name = ledger
        .accounts()
        .iter()
        .find(|a| a.kind() == AccountKind::Exchange)
        .unwrap()
        .name()
        .to_owned();
    let before: Vec<usize> = draft.holdings_of(&name).map(|(index, _)| index).collect();
    let added = draft.add_holding(&name, Holding::crypto(ledger::Crypto::Doge, dec("1")));
    assert_eq!(added, before.last().unwrap() + 1);
    draft.remove_holding(added);
    assert!(!draft.is_dirty());
}

#[test]
fn new_accounts_need_a_unique_name() {
    let ledger = demo_ledger();
    let mut draft = Draft::from_latest(&ledger, day("2099-01-01")).unwrap();
    let existing = ledger.accounts()[0].name().to_owned();
    assert!(
        draft
            .add_account(Account::new(existing, AccountKind::Bank, Region::Domestic))
            .is_err()
    );
    assert!(
        draft
            .add_account(Account::new("  ", AccountKind::Bank, Region::Domestic))
            .is_err()
    );
    draft
        .add_account(Account::new(
            " 新银行 ",
            AccountKind::Bank,
            Region::Domestic,
        ))
        .unwrap();
    assert!(
        draft
            .accounts()
            .iter()
            .any(|account| account.name() == "新银行")
    );
    assert!(draft.is_dirty());
}

#[test]
fn deleting_a_snapshot_keeps_at_least_one() {
    let ledger = demo_ledger();
    let date = ledger.snapshots()[0].date();
    let smaller = without_snapshot(&ledger, date).unwrap();
    assert_eq!(smaller.snapshots().len(), ledger.snapshots().len() - 1);
    assert!(without_snapshot(&ledger, day("1999-01-01")).is_err());

    let mut ledger = ledger;
    while ledger.snapshots().len() > 1 {
        ledger = without_snapshot(&ledger, ledger.snapshots()[0].date()).unwrap();
    }
    assert!(without_snapshot(&ledger, ledger.snapshots()[0].date()).is_err());
}

#[test]
fn every_demo_holding_survives_a_round_trip_through_its_form() {
    for snapshot in demo_ledger().snapshots() {
        for position in snapshot.positions() {
            let form = HoldingForm::from_holding(position.holding());
            assert_eq!(&form.to_holding().unwrap(), position.holding(), "{form:?}");
        }
    }
}

#[test]
fn forms_report_what_is_wrong_in_plain_words() {
    rust_i18n::set_locale("zh-CN");
    let today = day("2026-12-05");
    let mut stock = HoldingForm::blank(FormKind::Stock, today);
    assert!(stock.to_holding().is_err());
    stock.set_text(0, "600519.SS");
    assert!(stock.to_holding().unwrap_err().contains("600519"));
    stock.set_text(0, "aapl");
    stock.set_text(1, "abc");
    assert_eq!(stock.to_holding().unwrap_err(), "数量不是有效的数字");
    stock.set_text(1, "10");
    stock.set_text(2, "1,500.5");
    stock.set_choice(1);
    match stock.to_holding().unwrap() {
        Holding::Stock(position) => {
            assert_eq!(position.symbol().code(), "AAPL");
            assert_eq!(position.total_cost(), dec("1500.5"));
            assert_eq!(position.cost_currency(), Fiat::Usd);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_term_deposit_form_starts_today_for_a_year_and_needs_both_dates() {
    rust_i18n::set_locale("zh-CN");
    let form = HoldingForm::blank(FormKind::TermDeposit, day("2026-12-05"));
    assert_eq!(form.texts()[2], "2026-12-05");
    assert_eq!(form.texts()[3], "2027-12-05");

    let original = Holding::TermDeposit(
        ledger::TermDeposit::new("存单", dec("100"), Fiat::Cny, day("2027-01-01"))
            .with_purchase_date(day("2026-01-01")),
    );
    let mut form = HoldingForm::from_holding(&original);
    form.set_text(1, "200");
    match form.to_holding().unwrap() {
        Holding::TermDeposit(deposit) => {
            assert_eq!(deposit.amount(), dec("200"));
            assert_eq!(deposit.purchase_date(), Some(day("2026-01-01")));
        }
        other => panic!("{other:?}"),
    }
    form.set_text(3, "明年");
    assert!(form.to_holding().unwrap_err().contains("到期日"));
    form.set_text(3, "2027-01-01");
    form.set_text(2, "");
    assert!(form.to_holding().unwrap_err().contains("开始日"));
    form.set_text(2, "2027-01-01");
    assert!(form.to_holding().unwrap_err().contains("早于到期日"));
}

#[test]
fn a_term_deposit_return_is_computed_from_the_rate_and_the_dates() {
    let mut form = HoldingForm::blank(FormKind::TermDeposit, day("2026-01-01"));
    form.set_text(0, "一年期");
    form.set_text(1, "100000");
    // 没填年化：没有收益。
    let Holding::TermDeposit(deposit) = form.to_holding().unwrap() else {
        panic!("a term deposit")
    };
    assert_eq!(deposit.expected_return(), None);
    // 100000 × 2.1% × 365 / 365 = 2100。
    form.set_text(4, "2.1");
    let Holding::TermDeposit(deposit) = form.to_holding().unwrap() else {
        panic!("a term deposit")
    };
    assert_eq!(deposit.expected_return(), Some(dec("2100")));
}

#[test]
fn crypto_form_preserves_legacy_totals_and_recalculates_when_quantity_changes() {
    let original = Holding::Crypto(
        ledger::CryptoBalance::new(ledger::Crypto::Btc, dec("3"))
            .with_total_cost(dec("100"), Fiat::Usd),
    );
    let mut form = HoldingForm::from_holding(&original);
    assert_eq!(
        form.texts()[1].parse::<rust_decimal::Decimal>().unwrap(),
        dec("100") / dec("3")
    );
    assert_eq!(form.to_holding().unwrap(), original);

    form.set_text(1, "60000");
    form.set_text(0, "0.5");
    let Holding::Crypto(edited) = form.to_holding().unwrap() else {
        panic!("expected crypto");
    };
    assert_eq!(edited.unit_cost(), Some(dec("60000")));
    assert_eq!(edited.total_cost(), Some(dec("30000")));

    form.set_text(0, "0");
    let emptied = form.to_holding().unwrap();
    assert_eq!(HoldingForm::from_holding(&emptied).texts()[1], "60000");
}

#[test]
fn deposits_with_the_same_name_are_told_apart_by_maturity() {
    let deposit = |maturity: &str| {
        Holding::TermDeposit(ledger::TermDeposit::new(
            "定期存款",
            dec("1000"),
            Fiat::Cny,
            day(maturity),
        ))
    };
    assert_ne!(
        ledger::identity(&deposit("2027-01-31")),
        ledger::identity(&deposit("2029-01-31"))
    );
    assert_eq!(
        ledger::identity(&deposit("2027-01-31")),
        ledger::identity(&deposit("2027-01-31"))
    );
}
