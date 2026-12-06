use chrono::NaiveDate;
use ledger::{Fiat, FundPosition, Holding, Position, Snapshot};
use market::PriceBook;
use rust_decimal::Decimal;
use valuation::{Basis, fund_rows, non_fiat, value_snapshot};

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn snapshot() -> Snapshot {
    let date: NaiveDate = "2026-12-05".parse().unwrap();
    let fund = FundPosition::new("110011", "示例基金", dec("1000"), dec("2.5"))
        .with_nav_date("2026-12-04".parse().unwrap())
        .with_total_cost(dec("3000"));
    Snapshot::new(
        date,
        vec![
            Position::new("银行", Holding::Fund(fund)),
            Position::new("银行", Holding::fiat(Fiat::Cny, dec("100"))),
        ],
    )
}

#[test]
fn a_fund_is_worth_its_units_times_the_recorded_nav() {
    let book = PriceBook::new();
    let valuation = value_snapshot(&snapshot(), &book, Fiat::Cny, Basis::SnapshotDate);
    assert_eq!(valuation.net_worth(), dec("2600"));
    assert_eq!(valuation.missing(), 0);
}

#[test]
fn fund_rows_show_profit_and_count_toward_non_fiat_assets() {
    let book = PriceBook::new();
    let rows = fund_rows(&snapshot(), &book, Fiat::Cny);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].value, Some(dec("2500")));
    assert_eq!(rows[0].profit(), Some(dec("-500")));
    assert_eq!(non_fiat(&snapshot(), &book, Fiat::Cny).funds, dec("2500"));
}

mod gold_series {
    use chrono::{Duration, NaiveDate};
    use ledger::Fiat;
    use market::{Bar, PriceBook, Series};
    use rust_decimal::Decimal;
    use valuation::gold_per_gram_series;

    fn flat(symbol: &str, value: &str, days: i64) -> Series {
        let start: NaiveDate = "2026-11-01".parse().unwrap();
        let close: Decimal = value.parse().unwrap();
        Series {
            symbol: symbol.to_owned(),
            currency: String::new(),
            bars: (0..days)
                .map(|day| Bar {
                    date: start + Duration::days(day),
                    open: close,
                    high: close,
                    low: close,
                    close,
                })
                .collect(),
            events: Vec::new(),
            quote: None,
        }
    }

    #[test]
    fn gold_is_priced_per_gram_in_the_display_currency() {
        let mut book = PriceBook::new();
        book.insert(flat("GC=F", "3110.34768", 10)); // 每克 100 美元
        book.insert(flat("USDCNY=X", "7", 10));
        book.insert(flat("SGDCNY=X", "5", 10));
        let cny = gold_per_gram_series(&book, Fiat::Cny).unwrap();
        assert_eq!(cny.bars.len(), 10);
        assert_eq!(cny.bars[0].close, "700".parse().unwrap());
        let sgd = gold_per_gram_series(&book, Fiat::Sgd).unwrap();
        assert_eq!(sgd.bars[0].close, "140".parse().unwrap(), "700 CNY ÷ 5");
        assert!(gold_per_gram_series(&PriceBook::new(), Fiat::Cny).is_none());
    }
}
