use chrono::NaiveDate;
use ledger::{
    Account, AccountKind, Crypto, Fiat, GoldBar, Holding, Ledger, Position, Region, Snapshot,
    StockPosition, Symbol, TermDeposit,
};
use rust_decimal::Decimal;

/// 演示账本按中文建：语言是进程级的，各测试统一用中文，免得并行时名字对不上。
fn demo_ledger() -> ledger::Ledger {
    rust_i18n::set_locale("zh-CN");
    ledger::demo::ledger()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn accounts() -> Vec<Account> {
    vec![
        Account::new("银行", AccountKind::Bank, Region::Domestic),
        Account::new("公积金", AccountKind::ProvidentFund, Region::Domestic),
        Account::new("券商", AccountKind::Exchange, Region::Overseas),
        Account::new("金", AccountKind::Gold, Region::Domestic),
    ]
}

fn snapshot_with(positions: Vec<Position>) -> Vec<Snapshot> {
    vec![Snapshot::new(day("2026-11-30"), positions)]
}

fn issues_of(positions: Vec<Position>) -> Vec<String> {
    Ledger::new(accounts(), snapshot_with(positions))
        .expect_err("expected the ledger to be rejected")
        .issues()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn stock(code: &str, quantity: &str, cost: &str) -> Holding {
    Holding::Stock(StockPosition::new(
        Symbol::parse(code).unwrap(),
        dec(quantity),
        dec(cost),
        Fiat::Usd,
    ))
}

#[test]
fn accepts_negative_fiat_as_debt() {
    let positions = vec![Position::new("银行", Holding::fiat(Fiat::Cny, dec("-200")))];
    assert!(Ledger::new(accounts(), snapshot_with(positions)).is_ok());
}

#[test]
fn rejects_holdings_the_account_kind_cannot_hold() {
    rust_i18n::set_locale("zh-CN");
    let issues = issues_of(vec![
        Position::new("银行", stock("AAPL", "1", "1")),
        Position::new("金", Holding::fiat(Fiat::Cny, dec("1"))),
        Position::new("公积金", Holding::fiat(Fiat::Usd, dec("1"))),
    ]);
    assert_eq!(issues.len(), 3, "{issues:?}");
    assert!(issues[0].contains("银行类账户不能记录股票"));
    assert!(issues[1].contains("黄金账户不能记录法币余额"));
    assert!(issues[2].contains("公积金账户只能记人民币"));
}

#[test]
fn rejects_unregistered_accounts_and_empty_snapshots() {
    rust_i18n::set_locale("zh-CN");
    let issues = issues_of(vec![Position::new(
        "没登记",
        Holding::fiat(Fiat::Cny, dec("1")),
    )]);
    assert!(issues[0].contains("没登记") && issues[0].contains("没有登记"));

    let error = Ledger::new(accounts(), snapshot_with(vec![])).unwrap_err();
    assert!(error.to_string().contains("至少要有一项持仓"));
}

#[test]
fn rejects_duplicates_and_bad_values_together() {
    rust_i18n::set_locale("zh-CN");
    let issues = issues_of(vec![
        Position::new("券商", Holding::fiat(Fiat::Usd, dec("1"))),
        Position::new("券商", Holding::fiat(Fiat::Usd, dec("2"))),
        Position::new("券商", Holding::crypto(Crypto::Btc, dec("-1"))),
        Position::new("券商", stock("AAPL", "0", "-5")),
        Position::new(
            "金",
            Holding::GoldBar(GoldBar::new(" ", dec("0"), Some(dec("-1")))),
        ),
        Position::new(
            "银行",
            Holding::TermDeposit(
                TermDeposit::new("存单", dec("0"), Fiat::Cny, day("2026-01-01"))
                    .with_start_date(day("2026-02-01"))
                    .with_apr(dec("-1")),
            ),
        ),
    ]);
    // 全部一次报出，不是遇到第一个就停。
    assert!(issues.len() >= 9, "{issues:#?}");
    assert!(issues.iter().any(|issue| issue.contains("重复记录")));
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("开始日不能晚于到期日"))
    );
}

#[test]
fn rejects_duplicate_dates_and_account_names() {
    rust_i18n::set_locale("zh-CN");
    let mut registered = accounts();
    registered.push(Account::new("银行", AccountKind::Bank, Region::Domestic));
    let position = || vec![Position::new("银行", Holding::fiat(Fiat::Cny, dec("1")))];
    let snapshots = vec![
        Snapshot::new(day("2026-11-30"), position()),
        Snapshot::new(day("2026-11-30"), position()),
    ];
    let error = Ledger::new(registered, snapshots).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("账户名「银行」重复"), "{text}");
    assert!(text.contains("日期重复"), "{text}");
}

#[test]
fn snapshots_are_sorted_by_date() {
    let position = || vec![Position::new("银行", Holding::fiat(Fiat::Cny, dec("1")))];
    let ledger = Ledger::new(
        accounts(),
        vec![
            Snapshot::new(day("2026-12-31"), position()),
            Snapshot::new(day("2026-01-31"), position()),
        ],
    )
    .unwrap();
    assert_eq!(ledger.snapshots()[0].date(), day("2026-01-31"));
    assert_eq!(ledger.latest().unwrap().date(), day("2026-12-31"));
}

/// 快照序列化成 JSON 再读回来，经过同样的校验。
fn round_trip(ledger: &Ledger) -> Result<Ledger, ledger::ValidationError> {
    let snapshots = serde_json::to_string(ledger.snapshots()).unwrap();
    Ledger::new(
        ledger.accounts().to_vec(),
        serde_json::from_str(&snapshots).unwrap(),
    )
}

#[test]
fn holdings_round_trip_through_json_exactly() {
    let original = demo_ledger();
    assert_eq!(round_trip(&original).unwrap(), original);
    let json = serde_json::to_string(original.snapshots()).unwrap();
    // 数值保持字符串，不变成浮点。
    assert!(json.contains("\"amount\":\"243700\""));
    assert!(json.contains("\"apr\":\"3.25\""));
    assert!(json.contains("\"start_date\""));
}

#[test]
fn rejects_numbers_too_large_to_value_safely() {
    rust_i18n::set_locale("zh-CN");
    let fund = ledger::FundPosition::new(
        "110011",
        "黄金ETF联接",
        dec("100000000000000000000"),
        dec("10000000000"),
    );
    let issues = issues_of(vec![
        Position::new("银行", Holding::Fund(fund)),
        Position::new(
            "银行",
            Holding::fiat(Fiat::Cny, -ledger::MAX_VALUE - Decimal::ONE),
        ),
    ]);
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("110011的份额超出可记录范围")),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("金额超出可记录范围")),
        "{issues:?}"
    );
    // 上限本身是允许的。
    Ledger::new(
        accounts(),
        snapshot_with(vec![Position::new(
            "银行",
            Holding::fiat(Fiat::Cny, ledger::MAX_VALUE),
        )]),
    )
    .unwrap();
}

#[test]
fn a_term_deposit_with_only_a_total_return_gets_an_annual_rate_instead() {
    let demo = demo_ledger();
    let mut value = serde_json::to_value(demo.snapshots()).unwrap();
    let mut found = false;
    for snapshot in value.as_array_mut().unwrap() {
        for position in snapshot["positions"].as_array_mut().unwrap() {
            let holding = &mut position["holding"];
            if holding["kind"] == "term_deposit" && holding["name"] == "三年期大额存单" {
                // 旧写法：没有年化，只有到期总收益 50000 × 3.25% × 天数 / 365。
                let days = (day(holding["maturity_date"].as_str().unwrap())
                    - day(holding["start_date"].as_str().unwrap()))
                .num_days();
                let total = (dec("1625") * Decimal::from(days) / Decimal::from(365)).round_dp(2);
                let map = holding.as_object_mut().unwrap();
                map.remove("apr");
                map.insert("expected_return".into(), total.to_string().into());
                found = true;
            }
        }
    }
    assert!(found, "the demo has a term deposit");
    let ledger = Ledger::new(
        demo.accounts().to_vec(),
        serde_json::from_value(value).unwrap(),
    )
    .unwrap();
    let deposit = ledger
        .latest()
        .unwrap()
        .positions()
        .iter()
        .find_map(|position| match position.holding() {
            Holding::TermDeposit(deposit) => Some(deposit.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(deposit.apr(), Some("3.25".parse().unwrap()));
    // 写回时只有年化。
    assert!(
        !serde_json::to_string(ledger.snapshots())
            .unwrap()
            .contains("expected_return")
    );
}

#[test]
fn a_term_deposit_earns_simple_interest_day_by_day_until_maturity() {
    let deposit = TermDeposit::new("一年期", dec("36500"), Fiat::Cny, day("2027-01-01"))
        .with_start_date(day("2026-01-01"))
        .with_apr(dec("2"));
    // 36500 × 2% ÷ 365 = 每天 2 元。
    assert_eq!(deposit.interest_until(day("2025-12-01")), Some(dec("0")));
    assert_eq!(deposit.interest_until(day("2026-01-11")), Some(dec("20")));
    assert_eq!(
        deposit.interest_until(day("2030-01-01")),
        deposit.expected_return()
    );
    assert_eq!(deposit.expected_return(), Some(dec("730")));
    let no_rate = TermDeposit::new("无年化", dec("1000"), Fiat::Cny, day("2027-01-01"))
        .with_start_date(day("2026-01-01"));
    assert_eq!(no_rate.interest_until(day("2026-06-01")), None);
}
