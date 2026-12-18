use ledger::{Account, AccountKind, Fiat, Holding, Ledger, Position, Region, Snapshot, backup};
use store::{LATEST_VERSION, Store, StoreError};

/// 演示账本按中文建：语言是进程级的，各测试统一用中文，免得并行时名字对不上。
fn demo_ledger() -> ledger::Ledger {
    rust_i18n::set_locale("zh-CN");
    ledger::demo::ledger()
}

fn day(text: &str) -> chrono::NaiveDate {
    text.parse().unwrap()
}

#[test]
fn a_new_database_holds_an_empty_ledger() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.load_ledger().unwrap().is_empty());
}

#[test]
fn the_demo_ledger_survives_a_round_trip_exactly() {
    let mut store = Store::open_in_memory().unwrap();
    let original = demo_ledger();
    store.replace_ledger(&original).unwrap();
    assert_eq!(store.load_ledger().unwrap(), original);
}

#[test]
fn replacing_discards_the_previous_ledger() {
    let mut store = Store::open_in_memory().unwrap();
    store.replace_ledger(&demo_ledger()).unwrap();

    let small = Ledger::new(
        vec![Account::new("银行", AccountKind::Bank, Region::Domestic)],
        vec![Snapshot::new(
            day("2026-01-31"),
            vec![Position::new(
                "银行",
                Holding::fiat(Fiat::Cny, "-12.50".parse().unwrap()),
            )],
        )],
    )
    .unwrap();
    store.replace_ledger(&small).unwrap();
    assert_eq!(store.load_ledger().unwrap(), small);

    store.replace_ledger(&Ledger::default()).unwrap();
    assert!(store.load_ledger().unwrap().is_empty());
}

#[test]
fn decimal_scale_is_preserved() {
    let mut store = Store::open_in_memory().unwrap();
    let ledger = Ledger::new(
        vec![Account::new("银行", AccountKind::Bank, Region::Domestic)],
        vec![Snapshot::new(
            day("2026-01-31"),
            vec![Position::new(
                "银行",
                Holding::fiat(Fiat::Cny, "100.10".parse().unwrap()),
            )],
        )],
    )
    .unwrap();
    store.replace_ledger(&ledger).unwrap();
    let loaded = store.load_ledger().unwrap();
    let Holding::Fiat(balance) = loaded.snapshots()[0].positions()[0].holding() else {
        panic!("expected a fiat balance");
    };
    assert_eq!(balance.amount().to_string(), "100.10");
}

#[test]
fn an_imported_backup_persists() {
    let mut store = Store::open_in_memory().unwrap();
    let ledger = ledger::import(&backup::to_json(&demo_ledger())).unwrap();
    store.replace_ledger(&ledger).unwrap();
    assert_eq!(store.load_ledger().unwrap(), ledger);
}

#[test]
fn settings_and_meta_are_separate_key_value_stores() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.setting("appearance").unwrap(), None);
    store.set_setting("appearance", "dark").unwrap();
    store.set_setting("appearance", "light").unwrap();
    store.set_meta("appearance", "meta").unwrap();
    assert_eq!(
        store.setting("appearance").unwrap().as_deref(),
        Some("light")
    );
    assert_eq!(store.meta("appearance").unwrap().as_deref(), Some("meta"));
}

#[test]
fn data_persists_across_reopening() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested").join("yian.db");
    {
        let mut store = Store::open(&path).unwrap();
        store.replace_ledger(&demo_ledger()).unwrap();
        store.set_setting("currency", "USD").unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.load_ledger().unwrap(), demo_ledger());
    assert_eq!(store.setting("currency").unwrap().as_deref(), Some("USD"));
}

#[test]
fn a_term_deposit_with_only_a_total_return_gets_an_annual_rate_on_upgrade() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("yian.db");
    Store::open(&path)
        .unwrap()
        .replace_ledger(&demo_ledger())
        .unwrap();
    // 退回到第 7 版的样子：定期只存了到期总收益，没有年化；也还没有公司事件。
    // 到期总收益 = 50000 × 3.25% × 天数 / 365。
    let deposit = demo_ledger()
        .latest()
        .unwrap()
        .positions()
        .iter()
        .find_map(|position| match position.holding() {
            Holding::TermDeposit(deposit) => Some(deposit.clone()),
            _ => None,
        })
        .unwrap();
    let days = (deposit.maturity_date() - deposit.purchase_date().unwrap()).num_days();
    let total =
        (rust_decimal::Decimal::from(1625 * days) / rust_decimal::Decimal::from(365)).round_dp(2);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(&format!(
            "DROP TABLE corporate_event;
             ALTER TABLE coverage DROP COLUMN events;
             ALTER TABLE holding ADD COLUMN expected_return TEXT;
             UPDATE holding SET apr = NULL, expected_return = '{total}'
              WHERE label = '三年期大额存单';
             PRAGMA user_version = 7;"
        ))
        .unwrap();
    drop(connection);

    assert_eq!(
        Store::open(&path).unwrap().load_ledger().unwrap(),
        demo_ledger()
    );
}

#[test]
fn a_database_from_a_newer_app_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("yian.db");
    drop(Store::open(&path).unwrap());
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .pragma_update(None, "user_version", LATEST_VERSION + 1)
        .unwrap();
    drop(connection);

    assert!(matches!(
        Store::open(&path),
        Err(StoreError::TooNew { found, supported }) if found == LATEST_VERSION + 1 && supported == LATEST_VERSION
    ));
}

#[test]
fn unreadable_rows_are_reported_not_hidden() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("yian.db");
    let mut store = Store::open(&path).unwrap();
    store.replace_ledger(&demo_ledger()).unwrap();
    drop(store);

    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute("UPDATE holding SET quantity = 'oops' WHERE id = 1", [])
        .unwrap();
    drop(connection);

    let store = Store::open(&path).unwrap();
    assert!(matches!(store.load_ledger(), Err(StoreError::Corrupt(_))));
}

#[test]
fn backups_are_complete_copies_and_only_the_latest_are_kept() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(&directory.path().join("yian.db")).unwrap();
    store.replace_ledger(&demo_ledger()).unwrap();

    let backups = directory.path().join("backups");
    let mut last = None;
    // 多于 10 份，同一秒里的序号会出现两位数。
    for _ in 0..12 {
        last = Some(store.rotate_backup(&backups, 3).unwrap());
    }
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 3);
    assert!(last.as_ref().unwrap().exists(), "the newest copy is kept");

    // 副本本身是一个能打开的完整数据库。
    let copy = Store::open(&last.unwrap()).unwrap();
    assert_eq!(copy.load_ledger().unwrap(), demo_ledger());
}

mod prices {
    use chrono::{DateTime, NaiveDate, Utc};
    use market::{Bar, Quote, Series};
    use store::Store;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn bar(date: &str, close: &str) -> Bar {
        let close = close.parse().unwrap();
        Bar {
            date: day(date),
            open: close,
            high: close,
            low: close,
            close,
        }
    }

    fn series(bars: Vec<Bar>, quote: Option<&str>) -> Series {
        Series {
            symbol: "AAPL".to_owned(),
            currency: "USD".to_owned(),
            bars,
            events: Vec::new(),
            quote: quote.map(|price| Quote {
                price: price.parse().unwrap(),
                as_of: at("2026-12-04T21:00:00Z"),
            }),
        }
    }

    #[test]
    fn series_round_trip_through_the_cache() {
        let mut store = Store::open_in_memory().unwrap();
        let original = series(
            vec![bar("2026-11-27", "230.10"), bar("2026-11-30", "231.5")],
            Some("232.25"),
        );
        store
            .put_series(
                &original,
                day("2026-11-01"),
                day("2026-12-04"),
                at("2026-12-05T01:00:00Z"),
            )
            .unwrap();

        let book = store.load_price_book().unwrap();
        assert_eq!(book.series("AAPL").unwrap(), &original);
        let coverage = store.price_coverage().unwrap();
        assert_eq!(coverage["AAPL"].from, day("2026-11-01"));
        assert_eq!(coverage["AAPL"].to, day("2026-12-04"));
    }

    #[test]
    fn dividends_and_splits_round_trip_and_mark_the_range_complete() {
        let mut store = Store::open_in_memory().unwrap();
        let mut original = series(vec![bar("2026-11-27", "230.10")], None);
        original.events = vec![
            market::CorporateEvent::Dividend {
                date: day("2026-11-10"),
                amount: "0.26".parse().unwrap(),
            },
            market::CorporateEvent::Split {
                date: day("2026-11-20"),
                numerator: "4".parse().unwrap(),
                denominator: "1".parse().unwrap(),
            },
        ];
        store
            .put_series(
                &original,
                day("2026-11-01"),
                day("2026-12-04"),
                at("2026-12-05T01:00:00Z"),
            )
            .unwrap();
        assert_eq!(
            store.load_price_book().unwrap().series("AAPL").unwrap(),
            &original
        );
        assert!(store.price_coverage().unwrap()["AAPL"].events);
        store.clear_prices().unwrap();
        assert!(store.load_price_book().unwrap().is_empty());
    }

    #[test]
    fn a_cache_from_before_corporate_events_keeps_its_bars_but_needs_a_full_refetch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("yian.db");
        let mut store = Store::open(&path).unwrap();
        store
            .put_series(
                &series(vec![bar("2026-11-27", "1")], None),
                day("2026-01-01"),
                day("2026-11-30"),
                at("2026-12-01T00:00:00Z"),
            )
            .unwrap();
        drop(store);
        // 退回第 8 版：没有事件表，coverage 也没有 events 列。
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "DROP TABLE corporate_event;
                 ALTER TABLE coverage DROP COLUMN events;
                 PRAGMA user_version = 8;",
            )
            .unwrap();
        drop(connection);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(
            store
                .load_price_book()
                .unwrap()
                .series("AAPL")
                .unwrap()
                .bars
                .len(),
            1
        );
        assert!(!store.price_coverage().unwrap()["AAPL"].events);
        // 只补了一小段，旧范围仍然没带事件。
        store
            .put_series(
                &series(vec![bar("2026-12-01", "2")], None),
                day("2026-12-01"),
                day("2026-12-04"),
                at("2026-12-05T00:00:00Z"),
            )
            .unwrap();
        assert!(!store.price_coverage().unwrap()["AAPL"].events);
        // 整段重取以后就齐了。
        store
            .put_series(
                &series(vec![bar("2026-11-27", "1")], None),
                day("2026-01-01"),
                day("2026-12-04"),
                at("2026-12-05T01:00:00Z"),
            )
            .unwrap();
        assert!(store.price_coverage().unwrap()["AAPL"].events);
    }

    #[test]
    fn overlapping_ranges_merge_and_new_bars_replace_old_ones() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .put_series(
                &series(vec![bar("2026-11-27", "1")], None),
                day("2026-11-01"),
                day("2026-11-30"),
                at("2026-12-01T00:00:00Z"),
            )
            .unwrap();
        store
            .put_series(
                &series(vec![bar("2026-11-27", "2"), bar("2026-12-02", "3")], None),
                day("2026-11-20"),
                day("2026-12-04"),
                at("2026-12-05T00:00:00Z"),
            )
            .unwrap();

        let coverage = store.price_coverage().unwrap();
        assert_eq!(
            (coverage["AAPL"].from, coverage["AAPL"].to),
            (day("2026-11-01"), day("2026-12-04"))
        );
        let bars = &store
            .load_price_book()
            .unwrap()
            .series("AAPL")
            .unwrap()
            .bars
            .clone();
        let closes: Vec<String> = bars.iter().map(|bar| bar.close.to_string()).collect();
        assert_eq!(closes, ["2", "3"]);
    }

    #[test]
    fn a_gap_between_ranges_is_not_recorded_as_covered() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .put_series(
                &series(vec![], None),
                day("2026-01-01"),
                day("2026-01-31"),
                at("2026-02-01T00:00:00Z"),
            )
            .unwrap();
        store
            .put_series(
                &series(vec![], None),
                day("2026-06-01"),
                day("2026-06-30"),
                at("2026-07-01T00:00:00Z"),
            )
            .unwrap();
        let coverage = store.price_coverage().unwrap();
        assert_eq!(
            (coverage["AAPL"].from, coverage["AAPL"].to),
            (day("2026-06-01"), day("2026-06-30"))
        );
    }

    #[test]
    fn clearing_prices_leaves_the_ledger_alone() {
        let mut store = Store::open_in_memory().unwrap();
        store.replace_ledger(&super::demo_ledger()).unwrap();
        store
            .put_series(
                &series(vec![bar("2026-11-27", "1")], Some("2")),
                day("2026-11-01"),
                day("2026-11-30"),
                at("2026-12-01T00:00:00Z"),
            )
            .unwrap();
        store.clear_prices().unwrap();
        assert!(store.load_price_book().unwrap().is_empty());
        assert!(store.price_coverage().unwrap().is_empty());
        assert_eq!(store.load_ledger().unwrap(), super::demo_ledger());
    }
}

mod tool_data {
    use store::Store;

    #[test]
    fn items_are_kept_per_tool_in_order_and_can_be_updated_and_deleted() {
        let store = Store::open_in_memory().unwrap();
        let first = store.save_tool_item("savings", None, r#"{"a":1}"#).unwrap();
        let second = store.save_tool_item("savings", None, r#"{"a":2}"#).unwrap();
        store.save_tool_item("items", None, "{}").unwrap();

        let savings = store.tool_items("savings").unwrap();
        assert_eq!(
            savings.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [first, second]
        );

        store
            .save_tool_item("savings", Some(first), r#"{"a":9}"#)
            .unwrap();
        assert_eq!(store.tool_items("savings").unwrap()[0].1, r#"{"a":9}"#);

        store.delete_tool_item(second).unwrap();
        assert_eq!(store.tool_items("savings").unwrap().len(), 1);
        assert_eq!(store.tool_items("items").unwrap().len(), 1);
    }

    #[test]
    fn tool_data_is_not_part_of_the_ledger_and_survives_clearing_it() {
        let mut store = Store::open_in_memory().unwrap();
        store.replace_ledger(&super::demo_ledger()).unwrap();
        store.save_tool_item("items", None, "{}").unwrap();
        store.replace_ledger(&ledger::Ledger::default()).unwrap();
        assert_eq!(store.tool_items("items").unwrap().len(), 1);
    }
}

mod tool_schema_and_notices {
    use store::{NoticeRow, Store};

    #[test]
    fn data_from_an_older_tools_format_is_archived_once() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("yian.db");
        {
            let store = Store::open(&path).unwrap();
            store.save_tool_item("items", None, "{}").unwrap();
            // 假装这是旧格式留下的数据。
            store.set_meta("tools_schema", "2").unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert!(store.tool_items("items").unwrap().is_empty());
        assert_eq!(store.archived_tool_item_count().unwrap(), 1);
        assert_eq!(store.meta("tools_schema").unwrap().as_deref(), Some("3"));
        // 已经是当前格式时不再动。
        store.save_tool_item("items", None, "{}").unwrap();
        drop(store);
        assert_eq!(
            Store::open(&path)
                .unwrap()
                .tool_items("items")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn tools_data_from_a_newer_app_is_left_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("yian.db");
        {
            let store = Store::open(&path).unwrap();
            store.save_tool_item("items", None, "{}").unwrap();
            store.set_meta("tools_schema", "99").unwrap();
        }
        assert!(matches!(
            Store::open(&path),
            Err(store::StoreError::ToolsTooNew {
                found: 99,
                supported: 3
            })
        ));
        // 报错之后数据还在：换回新版本应用就能继续用。
        let connection = rusqlite::Connection::open(&path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM tool_item", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn replacing_tools_lets_later_items_refer_to_earlier_ids() {
        let mut store = Store::open_in_memory().unwrap();
        store.save_tool_item("items", None, "{}").unwrap();
        let cards = [
            ("liabilities".to_owned(), "{\"card\":1}".to_owned()),
            ("liabilities".to_owned(), "{\"card\":2}".to_owned()),
        ];
        store
            .replace_tool_items(&cards, |ids| {
                vec![(
                    "subscriptions".to_owned(),
                    format!("{{\"payment\":{}}}", ids[1]),
                )]
            })
            .unwrap();
        assert!(store.tool_items("items").unwrap().is_empty());
        let liabilities = store.tool_items("liabilities").unwrap();
        assert_eq!(liabilities.len(), 2);
        assert_eq!(
            store.tool_items("subscriptions").unwrap()[0].1,
            format!("{{\"payment\":{}}}", liabilities[1].0)
        );
    }

    fn notice(key: &str) -> NoticeRow {
        NoticeRow {
            key: key.to_owned(),
            kind: "card_due".to_owned(),
            source: "liability:1".to_owned(),
            title: "招行 还款".to_owned(),
            amount: Some("6320".to_owned()),
            currency: Some("CNY".to_owned()),
            due: "2026-12-08".to_owned(),
            created: "2026-12-05".to_owned(),
            resolved: None,
            orphaned: false,
        }
    }

    #[test]
    fn notices_are_upserted_and_never_deleted_by_saving() {
        let mut store = Store::open_in_memory().unwrap();
        store.save_notices(&[notice("a"), notice("b")]).unwrap();
        let mut changed = notice("a");
        changed.resolved = Some("2026-12-06".to_owned());
        changed.created = "ignored".to_owned();
        store.save_notices(&[changed]).unwrap();
        let rows = store.notices().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].resolved.as_deref(), Some("2026-12-06"));
        // 首次出现的日期不会被改写。
        assert_eq!(rows[0].created, "2026-12-05");
        store.clear_notices().unwrap();
        assert!(store.notices().unwrap().is_empty());
    }

    #[test]
    fn notices_are_not_part_of_the_ledger() {
        let mut store = Store::open_in_memory().unwrap();
        store.save_notices(&[notice("a")]).unwrap();
        store.replace_ledger(&super::demo_ledger()).unwrap();
        assert_eq!(store.notices().unwrap().len(), 1);
    }
}

mod local_fixture {
    use store::Store;

    #[test]
    fn the_real_ledger_survives_a_trip_through_the_database() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/local/yian-backup.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return; // 本机没有真实账本就跳过
        };
        let ledger = ledger::import(&text).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        store.replace_ledger(&ledger).unwrap();
        assert_eq!(store.load_ledger().unwrap(), ledger);
    }
}

#[test]
fn crypto_cost_round_trips_through_backup_and_storage() {
    let mut store = Store::open_in_memory().unwrap();
    let cost = ledger::CryptoBalance::new(ledger::Crypto::Btc, "0.25".parse().unwrap())
        .with_unit_cost("1234.50".parse().unwrap(), Fiat::Hkd);
    let legacy_cost = ledger::CryptoBalance::new(ledger::Crypto::Eth, "3".parse().unwrap())
        .with_total_cost("100".parse().unwrap(), Fiat::Usd);
    let original = Ledger::new(
        vec![Account::new(
            "交易所",
            AccountKind::Exchange,
            Region::Overseas,
        )],
        vec![Snapshot::new(
            day("2026-01-31"),
            vec![
                Position::new("交易所", Holding::Crypto(cost)),
                Position::new("交易所", Holding::Crypto(legacy_cost)),
                Position::new(
                    "交易所",
                    Holding::crypto(ledger::Crypto::Usdt, "1".parse().unwrap()),
                ),
            ],
        )],
    )
    .unwrap();
    let imported = backup::from_json(&backup::to_json(&original)).unwrap();
    assert_eq!(imported, original);
    store.replace_ledger(&imported).unwrap();
    assert_eq!(store.load_ledger().unwrap(), original);
}
