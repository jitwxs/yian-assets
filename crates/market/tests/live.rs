//! 真实网络测试：逐个请求演示账本用到的全部品种。默认不运行：
//! `cargo test -p market --test live -- --ignored --nocapture`

use chrono::Local;
use ledger::{Fiat, demo};
use market::{Client, PriceBook, needs};

#[test]
#[ignore = "needs network access to Yahoo Finance"]
fn every_symbol_the_demo_ledger_needs_can_be_fetched() {
    let today = Local::now().date_naive();
    let needed = needs(&demo::ledger(), Fiat::Cny, today);
    assert!(!needed.is_empty());

    let client = Client::new();
    let mut book = PriceBook::new();
    let mut failures = Vec::new();
    for need in &needed {
        match client.fetch(&need.symbol, need.from, need.to) {
            Ok(series) => {
                eprintln!(
                    "{:<10} {} bars, quote {}",
                    need.symbol,
                    series.bars.len(),
                    series
                        .quote
                        .map_or("-".to_owned(), |quote| quote.price.to_string())
                );
                assert!(!series.bars.is_empty(), "{} returned no bars", need.symbol);
                book.insert(series);
            }
            Err(error) => failures.push(format!("{}: {error}", need.symbol)),
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");

    // 非交易日回退：周日取上周五的收盘价。
    let sunday = chrono::NaiveDate::from_ymd_opt(2026, 11, 29).unwrap();
    let price = book
        .close_on("USDCNY=X", sunday)
        .expect("a close within the fallback window");
    assert!(price.date <= sunday);
}
