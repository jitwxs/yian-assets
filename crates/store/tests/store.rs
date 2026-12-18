use ledger::{Account, AccountKind, Fiat, Holding, Ledger, Position, Region, Snapshot};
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
fn a_database_from_an_older_app_is_kept_aside_and_replaced_by_an_empty_one() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("yian.db");
    {
        let mut store = Store::open(&path).unwrap();
        store.replace_ledger(&demo_ledger()).unwrap();
    }
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.pragma_update(None, "user_version", 9).unwrap();
    drop(connection);

    let store = Store::open(&path).unwrap();
    assert!(store.load_ledger().unwrap().snapshots().is_empty());
    let kept: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("yian-v9-") && name.ends_with(".db"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    // 留存的副本原样保留旧数据。
    let old = rusqlite::Connection::open(directory.path().join(&kept[0])).unwrap();
    let snapshots: i64 = old
        .query_row("SELECT COUNT(*) FROM snapshot", [], |row| row.get(0))
        .unwrap();
    assert_eq!(snapshots as usize, demo_ledger().snapshots().len());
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
    fn dividends_and_splits_round_trip() {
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
        store.clear_prices().unwrap();
        assert!(store.load_price_book().unwrap().is_empty());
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

mod tools_and_notices {
    use store::{NoticeRow, Store};

    #[test]
    fn clearing_removes_the_ledger_and_tools_but_keeps_settings() {
        let mut store = Store::open_in_memory().unwrap();
        store.replace_ledger(&super::demo_ledger()).unwrap();
        store.save_tool_item("items", None, "{}").unwrap();
        store.set_setting("currency", "USD").unwrap();
        store.clear_ledger_and_tools().unwrap();
        assert!(store.load_ledger().unwrap().snapshots().is_empty());
        assert!(!store.has_tool_items().unwrap());
        assert_eq!(store.setting("currency").unwrap().as_deref(), Some("USD"));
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

mod full_backup {
    use store::Store;

    #[test]
    fn backups_of_another_version_are_refused() {
        let store = Store::open_in_memory().unwrap();
        let json = store.export_full_json().unwrap();
        let old_format = json.replacen("\"version\": 2", "\"version\": 1", 1);
        assert!(Store::stage_full_json(&old_format).is_err());
        let old_schema = json.replacen(
            &format!("\"schema_version\": {}", store::LATEST_VERSION),
            "\"schema_version\": 9",
            1,
        );
        assert!(Store::stage_full_json(&old_schema).is_err());
    }
}

/// 本机真实数据（`tests/fixtures/local/`，不入库）：其中的整库备份要能读回。没有就跳过。
mod local_fixture {
    use store::Store;

    #[test]
    fn local_full_backups_stage_and_round_trip() {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/local");
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !text.contains("\"yian-full-backup\"") {
                continue;
            }
            let (backup, staged) = Store::stage_full_json(&text)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let ledger = staged.load_ledger().unwrap();
            let mut store = Store::open_in_memory().unwrap();
            store.apply_full(&backup).unwrap();
            assert_eq!(store.load_ledger().unwrap(), ledger, "{}", path.display());
        }
    }
}

#[test]
fn crypto_cost_round_trips_through_storage() {
    let mut store = Store::open_in_memory().unwrap();
    let cost = ledger::CryptoBalance::new(ledger::Crypto::Btc, "0.25".parse().unwrap())
        .with_unit_cost("1234.50".parse().unwrap(), Fiat::Hkd);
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
                Position::new(
                    "交易所",
                    Holding::crypto(ledger::Crypto::Usdt, "1".parse().unwrap()),
                ),
            ],
        )],
    )
    .unwrap();
    store.replace_ledger(&original).unwrap();
    assert_eq!(store.load_ledger().unwrap(), original);
}
