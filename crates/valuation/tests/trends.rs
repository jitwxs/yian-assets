use chrono::NaiveDate;
use ledger::{Account, AccountKind, Crypto, Fiat, Holding, Ledger, Position, Region, Snapshot};
use market::{Bar, PriceBook, Series};
use rust_decimal::Decimal;
use valuation::{
    Dimension, Period, Point, breakdown_between, breakdown_since, distribution, milestones, review,
    snapshot_candles,
};

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn bar(date: &str, close: &str) -> Bar {
    let close = dec(close);
    Bar {
        date: day(date),
        open: close,
        high: close,
        low: close,
        close,
    }
}

fn book(items: Vec<(&str, Vec<Bar>)>) -> PriceBook {
    let mut book = PriceBook::new();
    for (symbol, bars) in items {
        book.insert(Series {
            symbol: symbol.to_owned(),
            currency: "X".to_owned(),
            bars,
            events: Vec::new(),
            quote: None,
        });
    }
    book
}

fn snapshot(date: &str, positions: Vec<(&str, Holding)>) -> Snapshot {
    Snapshot::new(
        day(date),
        positions
            .into_iter()
            .map(|(a, h)| Position::new(a, h))
            .collect(),
    )
}

fn accounts() -> Vec<Account> {
    vec![
        Account::new("银行", AccountKind::Bank, Region::Domestic),
        Account::new("港卡", AccountKind::Bank, Region::Overseas),
        Account::new("交易所", AccountKind::Exchange, Region::Overseas),
    ]
}

#[test]
fn breakdown_splits_deposits_withdrawals_and_price_moves_and_sums_to_the_change() {
    let prices = book(vec![(
        "USDCNY=X",
        vec![bar("2026-10-31", "7"), bar("2026-11-30", "8")],
    )]);
    let previous = snapshot(
        "2026-10-31",
        vec![
            ("银行", Holding::fiat(Fiat::Cny, dec("1000"))),
            ("港卡", Holding::fiat(Fiat::Usd, dec("100"))),
        ],
    );
    let current = snapshot(
        "2026-11-30",
        vec![
            ("银行", Holding::fiat(Fiat::Cny, dec("700"))), // 取出 300
            ("港卡", Holding::fiat(Fiat::Usd, dec("150"))), // 存入 50 USD
            ("交易所", Holding::fiat(Fiat::Cny, dec("20"))), // 新账户 +20
        ],
    );
    let result = breakdown_between(&previous, &current, &prices, Fiat::Cny);
    assert_eq!(result.revaluation, dec("100")); // 100 USD × (8 − 7)
    assert_eq!(result.decrease, dec("300"));
    assert_eq!(result.increase, dec("420")); // 50 × 8 + 20

    let before = 1000 + 100 * 7;
    let after = 700 + 150 * 8 + 20;
    assert_eq!(result.total(), Decimal::from(after - before));
}

#[test]
fn breakdown_over_several_periods_still_sums_to_the_total_change() {
    let prices = book(vec![(
        "USDCNY=X",
        vec![
            bar("2026-09-30", "7"),
            bar("2026-10-31", "7.5"),
            bar("2026-11-30", "7.2"),
        ],
    )]);
    let ledger = Ledger::new(
        accounts(),
        vec![
            snapshot(
                "2026-09-30",
                vec![("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
            ),
            snapshot(
                "2026-10-31",
                vec![("港卡", Holding::fiat(Fiat::Usd, dec("120")))],
            ),
            snapshot(
                "2026-11-30",
                vec![("港卡", Holding::fiat(Fiat::Usd, dec("90")))],
            ),
        ],
    )
    .unwrap();
    let total = breakdown_since(&ledger, &prices, Fiat::Cny, day("2026-09-30"));
    assert_eq!(
        total.total(),
        dec("90") * dec("7.2") - dec("100") * dec("7")
    );

    // 只从第二期开始，就只含最后一段。
    let last = breakdown_since(&ledger, &prices, Fiat::Cny, day("2026-10-31"));
    assert_eq!(
        last.total(),
        dec("90") * dec("7.2") - dec("120") * dec("7.5")
    );
}

#[test]
fn distribution_groups_by_the_chosen_dimension_and_leaves_debt_out() {
    rust_i18n::set_locale("zh-CN");
    let prices = book(vec![
        ("USDCNY=X", vec![bar("2026-11-30", "7")]),
        ("BTC-USD", vec![bar("2026-11-30", "50000")]),
    ]);
    let ledger = Ledger::new(
        accounts(),
        vec![snapshot(
            "2026-11-30",
            vec![
                ("银行", Holding::fiat(Fiat::Cny, dec("1000"))),
                ("港卡", Holding::fiat(Fiat::Usd, dec("-10"))),
                ("交易所", Holding::crypto(Crypto::Btc, dec("0.01"))),
            ],
        )],
    )
    .unwrap();
    let snap = ledger.latest().unwrap();

    let by_asset = distribution(&ledger, snap, &prices, Fiat::Cny, Dimension::Asset);
    let labels: Vec<(&str, Decimal)> = by_asset
        .iter()
        .map(|slice| (slice.label.as_str(), slice.value))
        .collect();
    assert_eq!(
        labels,
        [("法币", dec("1000")), ("加密货币", dec("3500.00"))]
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
    );

    let by_region = distribution(&ledger, snap, &prices, Fiat::Cny, Dimension::Region);
    assert!(
        by_region
            .iter()
            .any(|slice| slice.label == Region::Domestic.label())
    );
    let by_kind = distribution(&ledger, snap, &prices, Fiat::Cny, Dimension::Kind);
    assert_eq!(by_kind.len(), 2);
    let by_currency = distribution(&ledger, snap, &prices, Fiat::Cny, Dimension::Currency);
    assert!(by_currency.iter().any(|slice| slice.label == "BTC"));
    assert!(
        !by_currency.iter().any(|slice| slice.label == "USD"),
        "debt is excluded"
    );
}

fn point(date: &str, net: &str) -> Point {
    Point {
        date: day(date),
        net_worth: dec(net),
        assets: dec(net),
        liabilities: Decimal::ZERO,
        missing: 0,
    }
}

#[test]
fn review_measures_each_period_from_the_previous_periods_close() {
    let points = [
        point("2025-12-31", "100"),
        point("2026-01-31", "110"),
        point("2026-02-28", "99"),
        point("2026-11-30", "150"),
    ];
    let years = review(&points, Period::Year);
    assert_eq!(years[0].label, "2026");
    assert_eq!(
        (years[0].start, years[0].end, years[0].change),
        (dec("100"), dec("150"), dec("50"))
    );
    assert_eq!(years[0].percent.unwrap(), dec("50"));
    assert_eq!(years[1].label, "2025");
    assert_eq!(
        years[1].change,
        Decimal::ZERO,
        "the first period has no earlier close"
    );

    let months = review(&points, Period::Month);
    assert_eq!(
        months
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["2026-11", "2026-02", "2026-01", "2025-12"]
    );
    assert_eq!(months[1].change, dec("-11"));
}

#[test]
fn milestones_are_an_adaptive_ladder() {
    let small = milestones(dec("50000"));
    assert!(small.achieved.is_empty());
    assert_eq!(small.next, dec("100000"));
    assert_eq!(small.progress, dec("50"));

    let mid = milestones(dec("320000"));
    assert_eq!(mid.achieved, [dec("100000"), dec("200000")]);
    assert_eq!(mid.next, dec("500000"));
    assert_eq!(mid.progress.round_dp(1), dec("40.0")); // (32 − 20) / (50 − 20)

    let big = milestones(dec("5000000"));
    assert_eq!(big.achieved.len(), 3);
    assert_eq!(*big.achieved.last().unwrap(), dec("5000000"));
    assert_eq!(big.next, dec("10000000"));

    let negative = milestones(dec("-5"));
    assert_eq!(negative.progress, Decimal::ZERO);
}

#[test]
fn snapshot_candles_connect_neighbours_and_merge_when_too_many() {
    let points = [
        point("2026-01-31", "100"),
        point("2026-02-28", "120"),
        point("2026-03-31", "90"),
        point("2026-04-30", "95"),
        point("2026-05-31", "130"),
    ];
    let candles = snapshot_candles(&points, 48);
    assert_eq!(candles.len(), 4);
    assert_eq!(
        (
            candles[1].open,
            candles[1].close,
            candles[1].high,
            candles[1].low
        ),
        (dec("120"), dec("90"), dec("120"), dec("90"))
    );
    assert_eq!(
        candles[1].open, candles[0].close,
        "each candle opens where the last closed"
    );

    let merged = snapshot_candles(&points, 2);
    assert_eq!(merged.len(), 2);
    assert_eq!(
        (
            merged[0].open,
            merged[0].close,
            merged[0].high,
            merged[0].low
        ),
        (dec("100"), dec("90"), dec("120"), dec("90"))
    );
    assert_eq!(merged[1].close, dec("130"));

    assert!(snapshot_candles(&points[..1], 48).is_empty());
}

mod analysis {
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use valuation::{Point, anomalies};

    fn point(date: &str, net: i64) -> Point {
        Point {
            date: date.parse::<NaiveDate>().unwrap(),
            net_worth: Decimal::from(net),
            assets: Decimal::from(net),
            liabilities: Decimal::ZERO,
            missing: 0,
        }
    }

    #[test]
    fn anomalies_rank_by_absolute_percent_change_and_skip_a_non_positive_base() {
        let points = [
            point("2026-01-01", 0),
            point("2026-02-01", 100),
            point("2026-03-01", 110),
            point("2026-04-01", 55),
            point("2026-05-01", 60),
        ];
        let found = anomalies(&points, 2);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].date.to_string(), "2026-04-01");
        assert_eq!(found[0].percent, Decimal::from(-50));
        assert_eq!(
            found[1].date.to_string(),
            "2026-03-01",
            "0 → 100 has no percent and is skipped"
        );
    }
}

#[test]
fn cumulative_return_excludes_cash_added_and_withdrawn() {
    let ledger = Ledger::new(
        accounts(),
        vec![
            snapshot(
                "2026-09-30",
                vec![("银行", Holding::fiat(Fiat::Cny, dec("1000")))],
            ),
            snapshot(
                "2026-10-31",
                vec![("银行", Holding::fiat(Fiat::Cny, dec("1200")))],
            ),
            snapshot(
                "2026-11-30",
                vec![("银行", Holding::fiat(Fiat::Cny, dec("900")))],
            ),
        ],
    )
    .unwrap();
    let prices = PriceBook::new();
    let points = valuation::history(&ledger, &prices, Fiat::Cny);
    assert_eq!(
        valuation::time_weighted_returns(&ledger, &prices, Fiat::Cny, points[0].date),
        points
            .iter()
            .map(|point| (point.date, Decimal::ZERO))
            .collect::<Vec<_>>()
    );
}

#[test]
fn the_profit_calendar_uses_the_holdings_of_the_record_before_each_day() {
    let coin = |amount: &str| Holding::Crypto(ledger::CryptoBalance::new(Crypto::Btc, dec(amount)));
    let ledger = Ledger::new(
        accounts(),
        vec![
            snapshot("2026-01-01", vec![("交易所", coin("1"))]),
            // 1-03 记录时增持到 2 枚：1-03 当天还按 1 枚算，1-04 起按 2 枚。
            snapshot("2026-01-03", vec![("交易所", coin("2"))]),
        ],
    )
    .unwrap();
    let prices = book(vec![
        (
            "BTC-USD",
            vec![
                bar("2026-01-01", "100"),
                bar("2026-01-02", "110"),
                bar("2026-01-03", "105"),
                bar("2026-01-04", "120"),
            ],
        ),
        ("USDCNY=X", vec![bar("2026-01-01", "7")]),
    ]);
    let days = valuation::daily_pnl(
        &ledger,
        &prices,
        Fiat::Usd,
        day("2026-01-01"),
        day("2026-01-31"),
    );
    let got: Vec<(NaiveDate, Decimal)> = days.into_iter().collect();
    assert_eq!(
        got,
        [
            (day("2026-01-02"), dec("10")),
            (day("2026-01-03"), dec("-5")),
            (day("2026-01-04"), dec("30")),
        ]
    );
}

#[test]
fn time_weighted_returns_chain_each_period_and_ignore_deposits() {
    // 100 USD：7 → 8 涨 1/7；期间又存入一大笔人民币，再从 8 → 6 跌 25%。
    let prices = book(vec![(
        "USDCNY=X",
        vec![
            bar("2026-09-30", "7"),
            bar("2026-10-31", "8"),
            bar("2026-11-30", "6"),
        ],
    )]);
    let ledger = Ledger::new(
        accounts(),
        vec![
            snapshot(
                "2026-09-30",
                vec![("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
            ),
            snapshot(
                "2026-10-31",
                vec![
                    ("港卡", Holding::fiat(Fiat::Usd, dec("100"))),
                    ("银行", Holding::fiat(Fiat::Cny, dec("10000"))),
                ],
            ),
            snapshot(
                "2026-11-30",
                vec![
                    ("港卡", Holding::fiat(Fiat::Usd, dec("100"))),
                    ("银行", Holding::fiat(Fiat::Cny, dec("10000"))),
                ],
            ),
        ],
    )
    .unwrap();
    let returns = valuation::time_weighted_returns(&ledger, &prices, Fiat::Cny, day("2026-09-30"));
    let percents: Vec<f64> = returns
        .iter()
        .map(|(_, percent)| rust_decimal::prelude::ToPrimitive::to_f64(percent).unwrap())
        .collect();
    assert_eq!(percents[0], 0.0);
    assert!((percents[1] - 100.0 / 7.0).abs() < 1e-9);
    // 第二段：−200 ÷ (800 + 10000)，存入的钱摊薄了跌幅。
    let second = -200.0 / 10_800.0;
    assert!((percents[2] - ((8.0 / 7.0) * (1.0 + second) - 1.0) * 100.0).abs() < 1e-9);
    // 从第二期开始算，起点归零。
    let later = valuation::time_weighted_returns(&ledger, &prices, Fiat::Cny, day("2026-10-01"));
    assert_eq!(later[0], (day("2026-10-31"), Decimal::ZERO));
    assert_eq!(later.len(), 2);
}
