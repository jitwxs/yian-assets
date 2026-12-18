use chrono::{DateTime, NaiveDate};
use ledger::{
    Crypto, Fiat, GoldBar, Holding, Position, Snapshot, StockPosition, Symbol, TermDeposit,
};
use market::{Bar, PriceBook, Quote, Series};
use rust_decimal::Decimal;
use valuation::{
    TermStatus, crypto_rows, gold_summary, non_fiat, scenario_value, stock_rows, term_rows,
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

fn series(symbol: &str, bars: Vec<Bar>) -> Series {
    Series {
        symbol: symbol.to_owned(),
        currency: "X".to_owned(),
        bars,
        events: Vec::new(),
        quote: None,
    }
}

fn book(items: Vec<Series>) -> PriceBook {
    let mut book = PriceBook::new();
    for item in items {
        book.insert(item);
    }
    book
}

fn stock(code: &str, quantity: &str, cost: &str, currency: Fiat) -> Holding {
    Holding::Stock(StockPosition::new(
        Symbol::parse(code).unwrap(),
        dec(quantity),
        dec(cost),
        currency,
    ))
}

fn snapshot(positions: Vec<(&str, Holding)>) -> Snapshot {
    Snapshot::new(
        day("2026-11-30"),
        positions
            .into_iter()
            .map(|(account, holding)| Position::new(account, holding))
            .collect(),
    )
}

fn prices() -> PriceBook {
    book(vec![
        series("USDCNY=X", vec![bar("2026-11-30", "7")]),
        series("HKDCNY=X", vec![bar("2026-11-30", "0.9")]),
        series(
            "AAPL",
            vec![bar("2026-11-27", "200"), bar("2026-11-30", "210")],
        ),
        series("0700.HK", vec![bar("2026-11-30", "350")]),
        series("BTC-USD", vec![bar("2026-11-30", "50000")]),
        series("GC=F", vec![bar("2026-11-30", "3110.34768")]),
    ])
}

#[test]
fn stocks_merge_across_accounts_and_report_profit_and_change() {
    let snap = snapshot(vec![
        ("券商 A", stock("AAPL", "10", "1500", Fiat::Usd)),
        ("券商 B", stock("AAPL", "5", "900", Fiat::Usd)),
        ("券商 A", stock("0700.HK", "100", "30000", Fiat::Hkd)),
    ]);
    let rows = stock_rows(&snap, &prices(), Fiat::Cny);
    let aapl = rows.iter().find(|row| row.symbol == "AAPL").unwrap();
    assert_eq!(aapl.quantity, dec("15"));
    assert_eq!(aapl.accounts.len(), 2);
    assert_eq!(aapl.cost.unwrap(), dec("16800")); // 2400 USD × 7
    assert_eq!(aapl.value.unwrap(), dec("22050")); // 15 × 210 × 7
    assert_eq!(aapl.profit.unwrap(), dec("5250"));
    assert_eq!(aapl.profit_percent.unwrap().round_dp(2), dec("31.25"));
    assert_eq!(aapl.change_percent.unwrap().round_dp(1), dec("5.0")); // 200 → 210
    assert_eq!(aapl.average_cost().unwrap(), dec("1120"));

    // 市值大的排前面：AAPL 22050，腾讯 100 × 350 × 0.9 = 31500。
    assert_eq!(rows[0].symbol, "0700.HK");
    let total: Decimal = rows.iter().filter_map(|row| row.share).sum();
    let stocks_only = non_fiat(&snap, &prices(), Fiat::Cny);
    assert_eq!(stocks_only.stocks, dec("53550"));
    assert_eq!(total.round_dp(6), dec("100"));
}

#[test]
fn a_stock_without_a_price_has_no_value_but_still_lists() {
    let snap = snapshot(vec![("券商", stock("NVDA", "2", "300", Fiat::Usd))]);
    let rows = stock_rows(&snap, &prices(), Fiat::Cny);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].value, None);
    assert_eq!(rows[0].profit, None);
    assert_eq!(rows[0].cost.unwrap(), dec("2100"));
}

#[test]
fn the_live_quote_drives_the_current_price_and_the_change() {
    let mut aapl = series(
        "AAPL",
        vec![bar("2026-11-27", "200"), bar("2026-11-30", "210")],
    );
    aapl.quote = Some(Quote {
        price: dec("231"),
        as_of: DateTime::from_timestamp(1_796_400_000, 0).unwrap(), // 2026-12-04
    });
    let book = book(vec![aapl, series("USDCNY=X", vec![bar("2026-11-30", "7")])]);
    let snap = snapshot(vec![("券商", stock("AAPL", "1", "100", Fiat::Usd))]);
    let row = &stock_rows(&snap, &book, Fiat::Cny)[0];
    assert_eq!(row.price.unwrap(), dec("231"));
    assert_eq!(row.change_percent.unwrap().round_dp(1), dec("10.0")); // 相对 210
}

#[test]
fn crypto_merges_by_asset_with_usd_conversion_and_shares_sum_to_one_hundred() {
    let snap = snapshot(vec![
        ("OKX", Holding::crypto(Crypto::Btc, dec("0.1"))),
        ("币安", Holding::crypto(Crypto::Btc, dec("0.1"))),
        ("OKX", Holding::crypto(Crypto::Usdg, dec("1000"))),
        ("OKX", Holding::crypto(Crypto::Eth, dec("1"))),
    ]);
    let rows = crypto_rows(&snap, &prices(), Fiat::Cny);
    assert_eq!(rows[0].asset, Crypto::Btc);
    assert_eq!(rows[0].amount, dec("0.2"));
    assert_eq!(rows[0].value.unwrap(), dec("70000")); // 0.2 × 50000 × 7
    assert_eq!(rows[0].accounts.len(), 2);
    let eth = rows.iter().find(|row| row.asset == Crypto::Eth).unwrap();
    assert_eq!(eth.value, None, "ETH has no price here");
    let usdg = rows.iter().find(|row| row.asset == Crypto::Usdg).unwrap();
    assert_eq!(usdg.value.unwrap(), dec("7000"));
}

#[test]
fn gold_adds_bars_and_grams_and_supports_a_what_if_price() {
    let snap = snapshot(vec![
        (
            "实物金",
            Holding::GoldBar(GoldBar::new("金条", dec("10"), Some(dec("5000")))),
        ),
        (
            "实物金",
            Holding::GoldBar(GoldBar::new("吊坠", dec("2"), None)),
        ),
        ("金账户", Holding::gold(dec("8"))),
    ]);
    let prices = prices();
    let summary = gold_summary(&snap, &prices, Fiat::Cny);
    assert_eq!(summary.total_grams, dec("20"));
    assert_eq!(summary.balance_grams, dec("8"));
    assert_eq!(summary.bars[0].cost.unwrap(), dec("5000"));
    assert_eq!(summary.bars[1].cost, None);
    assert_eq!(summary.value.unwrap().round_dp(4), dec("14000")); // 20g × 100 USD × 7
    assert_eq!(summary.usd_per_ounce.unwrap(), dec("3110.34768"));

    // 金价涨到 2 倍，总值也是 2 倍。
    let doubled = scenario_value(
        dec("20"),
        dec("6220.69536"),
        &prices,
        day("2026-11-30"),
        Fiat::Cny,
    )
    .unwrap();
    assert_eq!(doubled.round_dp(4), dec("28000"));
}

#[test]
fn term_deposits_are_sorted_by_maturity_and_flagged() {
    let today = day("2026-12-05");
    let snap = snapshot(vec![
        (
            "银行",
            Holding::TermDeposit(TermDeposit::new(
                "远期",
                dec("1000"),
                Fiat::Cny,
                day("2028-01-01"),
            )),
        ),
        (
            "银行",
            Holding::TermDeposit(TermDeposit::new(
                "已过期",
                dec("1000"),
                Fiat::Cny,
                day("2026-12-01"),
            )),
        ),
        (
            "银行",
            Holding::TermDeposit(
                TermDeposit::new("本月", dec("10000"), Fiat::Cny, day("2026-12-25"))
                    .with_start_date(day("2025-12-25"))
                    .with_apr(dec("2")),
            ),
        ),
        (
            "银行",
            Holding::TermDeposit(
                // 有年化、没有开始日：天数不知道，收益算不出来。
                TermDeposit::new("缺开始日", dec("10000"), Fiat::Cny, day("2027-06-01"))
                    .with_apr(dec("2")),
            ),
        ),
    ]);
    let rows = term_rows(&snap, &prices(), Fiat::Cny, today);
    let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["已过期", "本月", "缺开始日", "远期"]);
    assert_eq!(rows[0].status, TermStatus::Expired);
    assert_eq!(rows[1].status, TermStatus::Soon);
    assert_eq!(rows[1].days_left, 20);
    assert_eq!(rows[2].status, TermStatus::Active);

    assert_eq!(rows[1].expected_return, Some(dec("200"))); // 10000 × 2% × 365/365
    assert_eq!(rows[2].expected_return, None);
    assert_eq!(rows[3].expected_return, None);
}

#[test]
fn held_movers_rank_by_absolute_percent_and_deduplicate_symbols() {
    let snapshot = snapshot(vec![
        ("券商 A", stock("AAPL", "1", "150", Fiat::Usd)),
        ("券商 B", stock("AAPL", "2", "300", Fiat::Usd)),
        ("券商 B", stock("0700.HK", "2", "300", Fiat::Hkd)),
        ("交易所", Holding::crypto(Crypto::Btc, Decimal::ONE)),
    ]);
    let mut book = prices();
    let now = chrono::Local::now();
    let mut btc = series("BTC-USD", vec![bar("2026-11-27", "70000")]);
    btc.quote = Some(Quote {
        price: dec("50000"),
        as_of: now.to_utc(),
    });
    book.insert(btc);
    book.insert_crypto_open(
        "BTC-USD".to_owned(),
        Quote {
            price: dec("62500"),
            as_of: market::day_start(now).unwrap(),
        },
    );
    let movers = valuation::top_movers(&snapshot, &book, Fiat::Cny, 4);
    assert_eq!(
        movers
            .iter()
            .map(|item| (item.code.as_str(), item.percent))
            .collect::<Vec<_>>(),
        [("BTC", dec("-20")), ("AAPL", dec("5"))]
    );
    assert_eq!(
        valuation::top_movers(&snapshot, &book, Fiat::Cny, 1),
        movers[..1]
    );
}

#[test]
fn today_movers_skip_symbols_without_a_quote_from_today() {
    let snapshot = snapshot(vec![
        ("券商", stock("AAPL", "1", "150", Fiat::Usd)),
        ("交易所", Holding::crypto(Crypto::Btc, Decimal::ONE)),
    ]);
    let mut book = prices();
    let now = chrono::Local::now();
    let mut btc = series("BTC-USD", vec![bar("2026-11-27", "70000")]);
    btc.quote = Some(Quote {
        price: dec("50000"),
        as_of: now.to_utc(),
    });
    book.insert(btc);
    book.insert_crypto_open(
        "BTC-USD".to_owned(),
        Quote {
            price: dec("62500"),
            as_of: market::day_start(now).unwrap(),
        },
    );
    let all = valuation::top_movers(&snapshot, &book, Fiat::Cny, 4);
    assert_eq!(all.len(), 2);
    let today = valuation::today_movers(&snapshot, &book, Fiat::Cny, 4);
    assert_eq!(
        today
            .iter()
            .map(|item| item.code.as_str())
            .collect::<Vec<_>>(),
        ["BTC"]
    );
}

#[test]
fn gold_mover_matches_the_quote_page_in_the_display_currency() {
    let snapshot = snapshot(vec![
        ("金库", Holding::gold(dec("12"))),
        (
            "金库",
            Holding::GoldBar(GoldBar::new("金条", dec("20"), None)),
        ),
    ]);
    let book = book(vec![
        series(
            "GC=F",
            vec![
                bar("2026-11-27", "3110.34768"),
                bar("2026-11-30", "3110.34768"),
            ],
        ),
        series(
            "USDCNY=X",
            vec![bar("2026-11-27", "7"), bar("2026-11-30", "7.7")],
        ),
    ]);
    let moves = valuation::top_movers(&snapshot, &book, Fiat::Cny, 4);
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].code, "GOLD");
    assert_eq!(moves[0].currency, Fiat::Cny);
    assert_eq!(moves[0].price, dec("770"));
    assert_eq!(moves[0].percent, dec("10"));
    let mut gold_book = PriceBook::new();
    gold_book.insert(valuation::gold_per_gram_series(&book, Fiat::Cny).unwrap());
    let quotes = market::stats(&gold_book, "GOLD", market::Span::default()).unwrap();
    assert_eq!(moves[0].price, quotes.price);
    assert_eq!(Some(moves[0].percent), quotes.change_percent);
}

#[test]
fn crypto_costs_convert_across_currencies_and_require_complete_totals() {
    let btc = |amount, unit_cost, currency| {
        Holding::Crypto(
            ledger::CryptoBalance::new(Crypto::Btc, dec(amount))
                .with_unit_cost(dec(unit_cost), currency),
        )
    };
    let first = btc("0.1", "40000", Fiat::Usd);
    let second = btc("0.1", "280000", Fiat::Cny);
    let prices = prices();
    let complete = snapshot(vec![("OKX", first.clone()), ("币安", second)]);
    let rows = crypto_rows(&complete, &prices, Fiat::Cny);
    assert_eq!(rows[0].cost, Some(dec("56000")));
    assert_eq!(rows[0].average_cost(), Some(dec("280000")));
    assert_eq!(rows[0].profit, Some(dec("14000")));
    assert_eq!(rows[0].profit_percent, Some(dec("25")));
    assert_eq!(
        valuation::holding_pnl(&complete, &prices, Fiat::Cny).amount,
        dec("14000")
    );
    assert_eq!(
        valuation::unit_prices(&first, &prices, complete.date(), Fiat::Cny),
        Some((Fiat::Usd, Some(dec("50000")), Some(dec("40000")))),
    );

    let incomplete = snapshot(vec![
        ("OKX", first),
        ("币安", Holding::crypto(Crypto::Btc, dec("0.1"))),
    ]);
    let rows = crypto_rows(&incomplete, &prices, Fiat::Cny);
    assert_eq!(rows[0].value, Some(dec("70000")));
    assert_eq!(rows[0].cost, None);
    assert_eq!(rows[0].profit, None);
    let known = valuation::holding_pnl(&incomplete, &prices, Fiat::Cny);
    assert_eq!(known.count, 1);
    assert_eq!(known.amount, dec("7000"));

    let missing_fx = snapshot(vec![("OKX", btc("0.1", "40000", Fiat::Sgd))]);
    assert_eq!(crypto_rows(&missing_fx, &prices, Fiat::Cny)[0].profit, None);
    assert_eq!(
        valuation::holding_pnl(&missing_fx, &prices, Fiat::Cny).count,
        0
    );
}

#[test]
fn yearly_dividends_multiply_the_held_shares_and_convert_to_the_display_currency() {
    let mut prices = prices();
    let dividend = |date: &str, amount: &str| market::CorporateEvent::Dividend {
        date: day(date),
        amount: dec(amount),
    };
    prices.insert(Series {
        events: vec![
            dividend("2025-11-01", "9"), // 一年以前，不算
            dividend("2026-05-10", "0.5"),
            dividend("2026-11-10", "0.5"),
        ],
        ..series("AAPL", Vec::new())
    });
    prices.insert(Series {
        events: vec![dividend("2026-06-01", "4")],
        ..series("0700.HK", Vec::new())
    });
    let snap = snapshot(vec![
        ("券商 A", stock("AAPL", "10", "1500", Fiat::Usd)),
        ("券商 B", stock("AAPL", "5", "900", Fiat::Usd)),
        ("券商 A", stock("0700.HK", "100", "30000", Fiat::Hkd)),
    ]);
    let today = day("2026-12-06");
    let income = valuation::dividend_income(&snap, &prices, Fiat::Cny, today);
    // AAPL：15 股 × 1 USD × 7 = 105；腾讯：100 股 × 4 HKD × 0.9 = 360。
    assert_eq!(income.total, dec("465"));
    assert_eq!(income.missing, 0);
    assert_eq!(
        income
            .rows
            .iter()
            .map(|row| row.symbol.as_str())
            .collect::<Vec<_>>(),
        vec!["0700.HK", "AAPL"]
    );
    let aapl = &income.rows[1];
    assert_eq!(
        (aapl.quantity, aapl.per_share, aapl.count),
        (dec("15"), dec("1"), 2)
    );
    assert_eq!(aapl.yield_percent.unwrap().round_dp(4), dec("0.4762")); // 1 ÷ 210

    // 没有 SGD 汇率：两只都折算不了。
    let missing = valuation::dividend_income(&snap, &prices, Fiat::Sgd, today);
    assert_eq!((missing.total, missing.missing), (Decimal::ZERO, 2));
}
