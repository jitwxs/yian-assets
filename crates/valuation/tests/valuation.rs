use chrono::{DateTime, NaiveDate};
use ledger::{
    Crypto, Fiat, GoldBar, Holding, Position, Snapshot, StockPosition, Symbol, TermDeposit,
};
use market::{Bar, PriceBook, Quote, Series};
use rust_decimal::Decimal;
use valuation::{Basis, Source, value_snapshot};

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

fn series(symbol: &str, currency: &str, bars: Vec<Bar>) -> Series {
    Series {
        symbol: symbol.to_owned(),
        currency: currency.to_owned(),
        bars,
        events: Vec::new(),
        quote: None,
    }
}

fn book(series: Vec<Series>) -> PriceBook {
    let mut book = PriceBook::new();
    for item in series {
        book.insert(item);
    }
    book
}

fn snapshot(date: &str, positions: Vec<Position>) -> Snapshot {
    Snapshot::new(day(date), positions)
}

fn p(account: &str, holding: Holding) -> Position {
    Position::new(account, holding)
}

fn stock(code: &str, quantity: &str, cost: &str, currency: Fiat) -> Holding {
    Holding::Stock(StockPosition::new(
        Symbol::parse(code).unwrap(),
        dec(quantity),
        dec(cost),
        currency,
    ))
}

#[test]
fn cny_needs_no_market_data() {
    let snap = snapshot(
        "2026-11-30",
        vec![p("银行", Holding::fiat(Fiat::Cny, dec("100.50")))],
    );
    let valuation = value_snapshot(&snap, &PriceBook::new(), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("100.50"));
    assert_eq!(valuation.positions()[0].source(), Source::Fixed);
    assert_eq!(valuation.missing(), 0);
}

#[test]
fn foreign_currency_uses_the_snapshot_day_rate_and_debt_is_a_liability() {
    let rates = series(
        "USDCNY=X",
        "CNY",
        vec![bar("2026-11-28", "7.0"), bar("2026-11-30", "7.2")],
    );
    let snap = snapshot(
        "2026-11-30",
        vec![
            p("港卡", Holding::fiat(Fiat::Usd, dec("1000"))),
            p("信用卡", Holding::fiat(Fiat::Cny, dec("-800"))),
        ],
    );
    let valuation = value_snapshot(&snap, &book(vec![rates]), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.assets(), dec("7200"));
    assert_eq!(valuation.liabilities(), dec("800"));
    assert_eq!(valuation.net_worth(), dec("6400"));
}

#[test]
fn a_weekend_snapshot_falls_back_to_the_previous_trading_day() {
    let rates = series("USDCNY=X", "CNY", vec![bar("2026-11-27", "7.0")]); // 周五
    let snap = snapshot(
        "2026-11-29",
        vec![p("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
    ); // 周日
    let valuation = value_snapshot(&snap, &book(vec![rates]), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("700"));
    assert_eq!(
        valuation.positions()[0].source(),
        Source::Market {
            as_of: day("2026-11-27")
        }
    );
    assert_eq!(valuation.max_price_lag_days(), Some(2));
}

#[test]
fn a_price_older_than_the_fallback_window_is_treated_as_missing() {
    let rates = series("USDCNY=X", "CNY", vec![bar("2026-11-01", "7.0")]);
    let snap = snapshot(
        "2026-11-30",
        vec![p("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
    );
    let valuation = value_snapshot(&snap, &book(vec![rates]), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.missing(), 1);
    assert_eq!(valuation.net_worth(), Decimal::ZERO);
}

#[test]
fn stocks_use_the_close_times_quantity_times_the_trading_currency_rate() {
    let snap = snapshot(
        "2026-11-30",
        vec![p("券商", stock("0700.HK", "200", "64000", Fiat::Hkd))],
    );
    let prices = book(vec![
        series("0700.HK", "HKD", vec![bar("2026-11-30", "350")]),
        series("HKDCNY=X", "CNY", vec![bar("2026-11-30", "0.9")]),
    ]);
    let valuation = value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("63000.0")); // 200 × 350 × 0.9
}

#[test]
fn a_stock_without_quotes_falls_back_to_cost_and_says_so() {
    let snap = snapshot(
        "2026-11-30",
        vec![p("券商", stock("AAPL", "10", "1500", Fiat::Usd))],
    );
    let prices = book(vec![series(
        "USDCNY=X",
        "CNY",
        vec![bar("2026-11-30", "7")],
    )]);
    let valuation = value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("10500"));
    assert_eq!(valuation.positions()[0].source(), Source::Cost);
    assert_eq!(valuation.cost_based(), 1);
}

#[test]
fn a_position_with_no_price_and_no_rate_is_excluded_not_guessed() {
    let snap = snapshot(
        "2026-11-30",
        vec![
            p("银行", Holding::fiat(Fiat::Cny, dec("100"))),
            p("券商", stock("AAPL", "10", "1500", Fiat::Usd)),
        ],
    );
    let valuation = value_snapshot(&snap, &PriceBook::new(), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("100"));
    assert_eq!(valuation.missing(), 1);
    assert_eq!(valuation.positions()[1].value(), None);
}

#[test]
fn gold_is_comex_dollars_per_ounce_converted_to_cny_per_gram() {
    let prices = book(vec![
        series("GC=F", "USD", vec![bar("2026-11-30", "3110.34768")]), // 每克恰好 100 美元
        series("USDCNY=X", "CNY", vec![bar("2026-11-30", "7")]),
    ]);
    let snap = snapshot(
        "2026-11-30",
        vec![
            p("黄金", Holding::gold(dec("2"))),
            p(
                "黄金",
                Holding::GoldBar(GoldBar::new("金条", dec("10"), Some(dec("5000")))),
            ),
        ],
    );
    let valuation = value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(
        valuation.positions()[0].value().unwrap().round_dp(4),
        dec("1400")
    ); // 2g × 100 × 7
    assert_eq!(
        valuation.positions()[1].value().unwrap().round_dp(4),
        dec("7000")
    );
}

#[test]
fn crypto_goes_through_usd_and_usdg_is_pegged_to_one_dollar() {
    let prices = book(vec![
        series("BTC-USD", "USD", vec![bar("2026-11-30", "50000")]),
        series("USDCNY=X", "CNY", vec![bar("2026-11-30", "7")]),
    ]);
    let snap = snapshot(
        "2026-11-30",
        vec![
            p("交易所", Holding::crypto(Crypto::Btc, dec("0.1"))),
            p("交易所", Holding::crypto(Crypto::Usdg, dec("100"))),
            p("交易所", Holding::crypto(Crypto::Eth, dec("1"))),
        ],
    );
    let valuation = value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.positions()[0].value().unwrap(), dec("35000.0"));
    assert_eq!(valuation.positions()[1].value().unwrap(), dec("700"));
    // USDG 的价格固定，但换成人民币用的汇率来自行情，所以来源标的是行情日期。
    assert!(matches!(
        valuation.positions()[1].source(),
        Source::Market { .. }
    ));
    assert_eq!(valuation.positions()[2].source(), Source::Missing);
}

#[test]
fn display_currency_divides_by_its_own_rate() {
    let prices = book(vec![series(
        "USDCNY=X",
        "CNY",
        vec![bar("2026-11-30", "7")],
    )]);
    let snap = snapshot(
        "2026-11-30",
        vec![p("银行", Holding::fiat(Fiat::Cny, dec("700")))],
    );
    let valuation = value_snapshot(&snap, &prices, Fiat::Usd, Basis::SnapshotDate);
    assert_eq!(valuation.currency(), Fiat::Usd);
    assert_eq!(valuation.net_worth(), dec("100"));

    // 计价货币的汇率缺失时，所有金额都无法折算。
    let valuation = value_snapshot(&snap, &PriceBook::new(), Fiat::Usd, Basis::SnapshotDate);
    assert_eq!(valuation.missing(), 1);
}

#[test]
fn term_deposits_are_valued_like_fiat_balances() {
    let prices = book(vec![series(
        "USDCNY=X",
        "CNY",
        vec![bar("2026-11-30", "7")],
    )]);
    let deposit = TermDeposit::new("美元定存", dec("1000"), Fiat::Usd, day("2027-01-01"));
    let snap = snapshot("2026-11-30", vec![p("银行", Holding::TermDeposit(deposit))]);
    let valuation = value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("7000"));
    assert_eq!(valuation.positions()[0].label(), "美元定存");
}

#[test]
fn latest_basis_prefers_the_live_quote_over_the_snapshot_close() {
    let mut rates = series("USDCNY=X", "CNY", vec![bar("2026-11-30", "7.0")]);
    rates.quote = Some(Quote {
        price: dec("7.5"),
        as_of: DateTime::from_timestamp(1_796_400_000, 0).unwrap(), // 2026-12-04
    });
    let prices = book(vec![rates]);
    let snap = snapshot(
        "2026-11-30",
        vec![p("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
    );

    assert_eq!(
        value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate).net_worth(),
        dec("700.0")
    );
    assert_eq!(
        value_snapshot(&snap, &prices, Fiat::Cny, Basis::Latest).net_worth(),
        dec("750.0")
    );
}

#[test]
fn with_no_prices_every_position_is_still_accounted_for() {
    let ledger = ledger::demo::ledger();
    let latest = ledger.latest().unwrap();
    let valuation = value_snapshot(latest, &PriceBook::new(), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.positions().len(), latest.positions().len());
    assert!(
        valuation.missing() > 0,
        "foreign balances cannot be valued without rates"
    );
    assert!(
        valuation.net_worth() > Decimal::ZERO,
        "CNY balances still count"
    );
}

#[test]
fn history_values_every_snapshot_on_its_own_date_and_change_handles_zero() {
    let rates = series(
        "USDCNY=X",
        "CNY",
        vec![bar("2026-10-30", "7"), bar("2026-11-30", "8")],
    );
    let ledger = ledger::Ledger::new(
        vec![ledger::Account::new(
            "港卡",
            ledger::AccountKind::Bank,
            ledger::Region::Overseas,
        )],
        vec![
            snapshot(
                "2026-10-30",
                vec![p("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
            ),
            snapshot(
                "2026-11-30",
                vec![p("港卡", Holding::fiat(Fiat::Usd, dec("100")))],
            ),
        ],
    )
    .unwrap();
    let points = valuation::history(&ledger, &book(vec![rates]), Fiat::Cny);
    assert_eq!(
        points
            .iter()
            .map(|point| point.net_worth)
            .collect::<Vec<_>>(),
        [dec("700"), dec("800")]
    );

    let (delta, percent) = valuation::change(points[0].net_worth, points[1].net_worth);
    assert_eq!(delta, dec("100"));
    assert_eq!(percent.unwrap().round_dp(2), dec("14.29"));
    assert_eq!(valuation::change(Decimal::ZERO, dec("5")).1, None);
}

#[test]
fn account_values_add_up_to_the_net_worth() {
    let snap = snapshot(
        "2026-11-30",
        vec![
            p("A", Holding::fiat(Fiat::Cny, dec("100"))),
            p("A", Holding::fiat(Fiat::Cny, dec("-30"))),
            p("B", Holding::fiat(Fiat::Cny, dec("5"))),
        ],
    );
    let valuation = value_snapshot(&snap, &PriceBook::new(), Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.account_value("A"), dec("70"));
    assert_eq!(
        valuation.account_value("B") + valuation.account_value("A"),
        valuation.net_worth()
    );
    assert_eq!(valuation.account_value("none"), Decimal::ZERO);
}

#[test]
fn display_rate_date_is_part_of_the_source_but_cost_stays_cost() {
    let rates = series("USDCNY=X", "CNY", vec![bar("2026-11-27", "7.2")]);
    let snap = snapshot(
        "2026-11-30",
        vec![
            p("银行", Holding::fiat(Fiat::Cny, dec("720"))),
            p("券商", stock("AAPL", "1", "100", Fiat::Usd)),
        ],
    );
    let valuation = value_snapshot(&snap, &book(vec![rates]), Fiat::Usd, Basis::SnapshotDate);
    assert_eq!(valuation.positions()[0].value(), Some(dec("100")));
    // 人民币本身是固定值，但折成美元要用 11-27 的汇率，价格日期如实标出。
    assert_eq!(
        valuation.positions()[0].source(),
        Source::Market {
            as_of: day("2026-11-27")
        }
    );
    assert_eq!(valuation.max_price_lag_days(), Some(3));
    assert_eq!(valuation.positions()[1].source(), Source::Cost);
    // 周末那几天不算偏旧；拿到一周后再看就是偏旧了。
    assert_eq!(valuation.oldest_price(), Some(day("2026-11-27")));
    assert_eq!(valuation.stale_price_days(day("2026-11-30")), None);
    assert_eq!(valuation.stale_price_days(day("2026-12-04")), Some(7));
}

#[test]
fn absurd_prices_fall_back_instead_of_overflowing() {
    let snap = snapshot(
        "2026-11-30",
        vec![p("券商", stock("AAPL", "1000000000000", "1", Fiat::Usd))],
    );
    let prices = book(vec![
        series(
            "AAPL",
            "USD",
            vec![bar("2026-11-30", "100000000000000000000")],
        ),
        series("USDCNY=X", "CNY", vec![bar("2026-11-30", "7")]),
    ]);
    let valuation = value_snapshot(&snap, &prices, Fiat::Cny, Basis::SnapshotDate);
    // 行情价乘出来会溢出，就像没有行情一样退回按成本估值。
    assert_eq!(valuation.positions()[0].value(), Some(dec("7")));
    assert_eq!(valuation.positions()[0].source(), Source::Cost);
}
