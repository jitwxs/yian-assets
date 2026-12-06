use ledger::{Holding, ai};

fn demo() -> ledger::Ledger {
    // 测试断言用中文的提示词和名字。
    rust_i18n::set_locale("zh-CN");
    ledger::demo::ledger()
}

fn date() -> chrono::NaiveDate {
    "2026-12-05".parse().unwrap()
}

#[test]
fn the_prompt_carries_the_accounts_the_latest_snapshot_and_a_slot_for_the_text() {
    let ledger = demo();
    let prompt = ai::prompt(&ledger, date());
    for account in ledger.accounts() {
        assert!(prompt.contains(account.name()), "{}", account.name());
    }
    assert!(prompt.contains(&ledger.latest().unwrap().date().to_string()));
    assert!(prompt.contains("2026-12-05"));
    assert!(
        prompt.trim_end().ends_with("然后发送）"),
        "the user's text goes below the last line"
    );
}

fn first_account(ledger: &ledger::Ledger) -> String {
    ledger
        .accounts()
        .iter()
        .find(|a| a.kind() == ledger::AccountKind::Exchange)
        .expect("the demo has an exchange")
        .name()
        .to_owned()
}

#[test]
fn a_unit_cost_becomes_a_total_cost_and_the_cost_currency_follows_the_market() {
    let ledger = demo();
    let account = first_account(&ledger);
    let reply = format!(
        "好的，结果如下：\n```json\n{{\"positions\":[{{\"account\":\"{account}\",\"holding\":{{\"kind\":\"stock\",\"symbol\":\"d05.si\",\"quantity\":\"50\",\"unit_cost\":\"41.25\"}}}}]}}\n```\n以上。"
    );
    let imported = ai::parse_reply(&ledger, &reply, date()).unwrap();
    assert_eq!(
        imported.date,
        date(),
        "the default date is used when the reply has none"
    );
    let Holding::Stock(stock) = imported.positions[0].holding() else {
        panic!("a stock")
    };
    assert_eq!(stock.symbol().code(), "D05.SI");
    assert_eq!(stock.total_cost().to_string(), "2062.5");
    assert_eq!(stock.cost_currency(), ledger::Fiat::Sgd);
}

#[test]
fn unchanged_copies_the_previous_holdings_of_that_account() {
    let ledger = demo();
    let account = first_account(&ledger);
    let reply = format!("{{\"positions\":[{{\"account\":\"{account}\",\"unchanged\":true}}]}}");
    let imported = ai::parse_reply(&ledger, &reply, date()).unwrap();
    let expected = ledger.latest().unwrap().holdings_of(&account).count();
    assert!(expected > 0);
    assert_eq!(imported.positions.len(), expected);
}

#[test]
fn problems_are_reported_with_paths_and_nothing_is_guessed() {
    let ledger = demo();
    let account = first_account(&ledger);
    let reply = format!(
        "{{\"new_accounts\":[{{\"name\":\"X\",\"kind\":\"nope\"}}],\"positions\":[\
         {{\"account\":\"不存在\",\"holding\":{{\"kind\":\"fiat\",\"currency\":\"CNY\",\"amount\":\"1\"}}}},\
         {{\"account\":\"{account}\",\"holding\":{{\"kind\":\"fiat\",\"currency\":\"EUR\",\"amount\":\"1\"}}}},\
         {{\"account\":\"{account}\"}}]}}"
    );
    let error = ai::parse_reply(&ledger, &reply, date()).unwrap_err();
    let paths: Vec<&str> = error.issues().iter().map(|i| i.path()).collect();
    assert!(paths.contains(&"new_accounts[0].kind"), "{paths:?}");
    assert!(paths.contains(&"positions[0].account"), "{paths:?}");
    assert!(paths.contains(&"positions[1].holding"), "{paths:?}");
    assert!(paths.contains(&"positions[2]"), "{paths:?}");
    assert!(ai::parse_reply(&ledger, "抱歉，我做不到", date()).is_err());
}

#[test]
fn a_domestic_fund_converts_its_unit_cost_and_lives_in_a_bank_account() {
    let ledger = demo();
    let bank = ledger
        .accounts()
        .iter()
        .find(|a| a.kind() == ledger::AccountKind::Bank)
        .unwrap()
        .name()
        .to_owned();
    let reply = format!(
        "{{\"positions\":[{{\"account\":\"{bank}\",\"holding\":{{\"kind\":\"fund\",\"code\":\"110011\",\"name\":\"示例基金\",\"units\":\"1000\",\"nav\":\"2.5000\",\"nav_date\":\"2026-12-04\",\"unit_cost\":\"2.2000\"}}}}]}}"
    );
    let imported = ai::parse_reply(&ledger, &reply, date()).unwrap();
    let Holding::Fund(fund) = imported.positions[0].holding() else {
        panic!("a fund")
    };
    assert_eq!(fund.value().round_dp(2).to_string(), "2500.00");
    assert_eq!(fund.total_cost().unwrap().round_dp(2).to_string(), "2200");
    assert_eq!(fund.nav_date().unwrap().to_string(), "2026-12-04");
}

#[test]
fn crypto_import_accepts_both_cost_formats_and_preserves_unit_price() {
    let ledger = demo();
    let account = first_account(&ledger);
    for (cost_fields, currency) in [
        (
            r#""unit_cost":"42000","cost_currency":"HKD""#,
            ledger::Fiat::Hkd,
        ),
        (r#""total_cost":"10500""#, ledger::Fiat::Usd),
    ] {
        let reply = format!(
            r#"{{"positions":[{{"account":"{account}","holding":{{"kind":"crypto","asset":"BTC","amount":"0.25",{cost_fields}}}}}]}}"#,
        );
        let imported = ai::parse_reply(&ledger, &reply, date()).unwrap();
        let Holding::Crypto(crypto) = imported.positions[0].holding() else {
            panic!("expected crypto");
        };
        assert_eq!(crypto.amount().to_string(), "0.25");
        assert_eq!(
            crypto.total_cost().unwrap().normalize().to_string(),
            "10500"
        );
        assert_eq!(
            crypto.cost_per_coin().unwrap().normalize().to_string(),
            "42000"
        );
        assert_eq!(
            crypto.unit_cost().is_some(),
            cost_fields.contains("unit_cost")
        );
        assert_eq!(crypto.cost_currency(), Some(currency));
    }
}

#[test]
fn unchanged_on_a_backdated_reply_copies_the_snapshot_before_that_date() {
    let ledger = demo();
    let account = first_account(&ledger);
    let snapshots = ledger.snapshots();
    assert!(snapshots.len() >= 3, "the demo has history");
    // 补录在倒数第二期和最新一期之间：应沿用倒数第二期。
    let earlier = &snapshots[snapshots.len() - 2];
    let backdated = earlier.date() + chrono::Duration::days(1);
    assert!(backdated < ledger.latest().unwrap().date());
    let reply = format!(
        "{{\"date\":\"{backdated}\",\"positions\":[{{\"account\":\"{account}\",\"unchanged\":true}}]}}"
    );
    let imported = ai::parse_reply(&ledger, &reply, date()).unwrap();
    let expected: Vec<_> = earlier
        .positions()
        .iter()
        .filter(|position| position.account() == account)
        .cloned()
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(imported.positions, expected);
}

#[test]
fn account_names_are_trimmed_before_they_are_checked() {
    let ledger = demo();
    let account = first_account(&ledger);
    let reply = format!(
        "{{\"new_accounts\":[{{\"name\":\"{account} \",\"kind\":\"exchange\"}}],\"positions\":[]}}"
    );
    let error = ai::parse_reply(&ledger, &reply, date()).unwrap_err();
    assert!(
        error
            .issues()
            .iter()
            .any(|issue| issue.message().contains("已经存在")),
        "{:?}",
        error.issues()
    );

    let reply = format!("{{\"positions\":[{{\"account\":\" {account}\",\"unchanged\":true}}]}}");
    assert!(ai::parse_reply(&ledger, &reply, date()).is_ok());
}
