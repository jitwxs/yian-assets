//! 演示账本：数值全是虚构的，日期以今天为基准，每次进入演示都是最近两年的数据。
//!
//! 覆盖全部账户类型和三种地区；持仓含人民币、美元、港币、新元现金，三个股票市场
//! （不同成本币种），加密货币（每枚成本、总成本、无成本），基金（有无成本），
//! 实物金、黄金克数，定期（有年化、无年化、即将到期、已到期）；有建仓、定投加仓、
//! 清仓，还有一笔大额支出造成的回撤和之后的回升。

use chrono::{Datelike, Duration, Local, NaiveDate};
use rust_decimal::Decimal;
use rust_i18n::t;

use crate::{
    Account, AccountKind, Crypto, CryptoBalance, Fiat, FundPosition, GoldBar, Holding, Ledger,
    Position, Region, Snapshot, StockPosition, Symbol, TermDeposit,
};

/// 记录期数：最近 25 个月末，跨三个自然年。
const PERIODS: usize = 25;

// 每期的余额，从最早一期到最近一期。第 15 期储蓄少了一大笔（买车），之后慢慢攒回来。
const SAVINGS: [i64; PERIODS] = [
    152_000, 166_200, 175_200, 177_500, 176_900, 179_200, 188_200, 202_400, 216_600, 225_600,
    227_900, 227_300, 229_600, 238_600, 167_800, 182_000, 191_000, 193_300, 192_700, 195_000,
    204_000, 218_200, 232_400, 241_400, 243_700,
];
const CREDIT: [i64; PERIODS] = [
    -1_800, -3_100, -2_500, -2_800, -3_000, -2_100, -3_200, -2_200, -3_000, -2_900, -2_400, -3_200,
    -2_000, -3_100, -2_600, -2_600, -3_100, -2_000, -3_200, -2_400, -2_900, -3_000, -2_200, -3_200,
    -2_100,
];
const HKD: [i64; PERIODS] = [
    13_500, 13_900, 12_400, 11_900, 13_700, 16_300, 16_700, 15_200, 14_600, 16_500, 19_000, 19_400,
    17_900, 17_400, 19_200, 21_800, 22_200, 20_700, 20_100, 22_000, 24_500, 24_900, 23_400, 22_900,
    24_700,
];
const WALLET: [i64; PERIODS] = [
    2_600, 3_300, 3_500, 3_000, 2_200, 1_700, 1_900, 2_600, 3_300, 3_500, 3_000, 2_200, 1_700,
    1_900, 2_600, 3_300, 3_500, 3_000, 2_200, 1_700, 1_900, 2_600, 3_300, 3_500, 2_900,
];
const USD: [i64; PERIODS] = [
    10_400, 9_700, 8_800, 9_200, 10_900, 12_800, 13_500, 12_800, 11_900, 12_300, 14_100, 15_900,
    16_600, 15_900, 15_100, 15_400, 17_200, 19_100, 19_700, 19_000, 18_200, 18_600, 20_300, 22_200,
    22_800,
];
const USDT: [i64; PERIODS] = [
    1_200, 1_600, 1_400, 1_200, 1_600, 2_000, 1_700, 1_500, 1_900, 2_300, 2_100, 1_900, 2_300,
    2_700, 2_500, 2_200, 2_600, 3_000, 2_800, 2_600, 3_000, 3_400, 3_200, 3_000, 3_400,
];
/// 定投基金的单位净值（万分之一元）。
const NAV: [i64; PERIODS] = [
    15_200, 15_614, 15_997, 16_317, 16_555, 16_696, 16_738, 16_691, 16_572, 16_407, 16_228, 16_069,
    15_959, 15_924, 15_981, 16_137, 16_388, 16_720, 17_109, 17_525, 17_937, 18_311, 18_621, 18_844,
    18_970,
];

fn number(value: i64) -> Decimal {
    Decimal::from(value)
}

fn stock(code: &str, quantity: i64, cost: i64, currency: Fiat) -> Holding {
    let symbol = Symbol::parse(code).expect("valid demo symbol");
    Holding::Stock(StockPosition::new(
        symbol,
        number(quantity),
        number(cost),
        currency,
    ))
}

/// 某月最后一天；`back` 是往前数几个月。
fn month_end(today: NaiveDate, back: u32) -> NaiveDate {
    let first = today.with_day(1).expect("first of month");
    let first = first
        .checked_sub_months(chrono::Months::new(back.saturating_sub(1)))
        .expect("demo dates stay in range");
    first - Duration::days(1)
}

fn months_after(date: NaiveDate, months: u32) -> NaiveDate {
    date.checked_add_months(chrono::Months::new(months))
        .expect("demo dates stay in range")
}

fn months_before(date: NaiveDate, months: u32) -> NaiveDate {
    date.checked_sub_months(chrono::Months::new(months))
        .expect("demo dates stay in range")
}

/// 以本机今天为基准的演示账本。
pub fn ledger() -> Ledger {
    ledger_at(Local::now().date_naive())
}

/// 以 `today` 为基准的演示账本：最近一期是上个月末。
pub fn ledger_at(today: NaiveDate) -> Ledger {
    // 名字先取一次：语言在别处切换时，账户和持仓也要用同一套名字。
    let [
        savings_account,
        card_account,
        hk_account,
        fund_account,
        wallet_account,
        broker_account,
        exchange_account,
        gold_account,
        paypal_account,
    ] = [
        "demo.account.savings",
        "demo.account.credit_card",
        "demo.account.hk_card",
        "demo.account.provident_fund",
        "demo.account.wallet",
        "demo.account.brokerage",
        "demo.account.exchange",
        "demo.account.gold",
        "demo.account.paypal",
    ]
    .map(|key| t!(key).into_owned());
    let [
        cd_name,
        term_name,
        matured_name,
        notice_name,
        bar_name,
        pendant_name,
        blue_chip_name,
        small_cap_name,
    ] = [
        "demo.holding.three_year_cd",
        "demo.holding.one_year_term",
        "demo.holding.matured_term",
        "demo.holding.notice_deposit",
        "demo.holding.gold_bar",
        "demo.holding.pendant",
        "demo.holding.blue_chip_fund",
        "demo.holding.small_cap_fund",
    ]
    .map(|key| t!(key).into_owned());
    use AccountKind::{Bank, Exchange, Gold, MobilePayment, ProvidentFund};
    use Region::{Domestic, Overseas, Unclassified};

    let accounts = vec![
        Account::new(savings_account.as_str(), Bank, Domestic),
        Account::new(card_account.as_str(), Bank, Domestic),
        Account::new(hk_account.as_str(), Bank, Overseas),
        Account::new(fund_account.as_str(), ProvidentFund, Domestic),
        Account::new(wallet_account.as_str(), MobilePayment, Domestic),
        Account::new(broker_account.as_str(), Exchange, Overseas),
        Account::new(exchange_account.as_str(), Exchange, Overseas),
        Account::new(gold_account.as_str(), Gold, Domestic),
        Account::new(paypal_account.as_str(), MobilePayment, Unclassified),
    ];

    let dates: Vec<NaiveDate> = (0..PERIODS)
        .map(|index| month_end(today, (PERIODS - index) as u32))
        .collect();

    // 三年期大额存单在第一期之前就买了；一年期两周后到期；另一笔上个月已到期还没处理；
    // 通知存款没有年化。
    let cd = TermDeposit::new(
        cd_name.as_str(),
        number(50_000),
        Fiat::Cny,
        months_after(months_before(dates[0], 3), 36),
    )
    .with_purchase_date(months_before(dates[0], 3))
    .with_apr(Decimal::new(325, 2));
    let term_maturity = today + Duration::days(14);
    let term = TermDeposit::new(term_name.as_str(), number(30_000), Fiat::Cny, term_maturity)
        .with_purchase_date(months_before(term_maturity, 12))
        .with_apr(Decimal::new(150, 2));
    let matured_on = today - Duration::days(30);
    let matured = TermDeposit::new(matured_name.as_str(), number(20_000), Fiat::Cny, matured_on)
        .with_purchase_date(months_before(matured_on, 6))
        .with_apr(Decimal::new(180, 2));
    let notice_start = today - Duration::days(60);
    let notice = TermDeposit::new(
        notice_name.as_str(),
        number(10_000),
        Fiat::Cny,
        today + Duration::days(120),
    )
    .with_purchase_date(notice_start);

    let mut fund_cost = Decimal::ZERO;
    let snapshots = dates
        .iter()
        .enumerate()
        .map(|(index, &day)| {
            let i = index as i64;
            let position = |account: &str, holding: Holding| Position::new(account, holding);
            let nav = Decimal::new(NAV[index], 4);
            // 每月定投 800 份，成本按当月净值累加。
            fund_cost += (nav * number(800)).round_dp(2);
            let mut positions = vec![
                position(
                    &savings_account,
                    Holding::fiat(Fiat::Cny, number(SAVINGS[index])),
                ),
                position(&savings_account, Holding::TermDeposit(cd.clone())),
                position(
                    &savings_account,
                    Holding::Fund(
                        FundPosition::new(
                            "005827",
                            blue_chip_name.as_str(),
                            number(20_000 + 800 * i),
                            nav,
                        )
                        .with_nav_date(day - Duration::days(1))
                        .with_total_cost(fund_cost + number(30_000)),
                    ),
                ),
                position(
                    &card_account,
                    Holding::fiat(Fiat::Cny, number(CREDIT[index])),
                ),
                position(&hk_account, Holding::fiat(Fiat::Hkd, number(HKD[index]))),
                position(
                    &fund_account,
                    Holding::fiat(Fiat::Cny, number(52_000 + 2_100 * i)),
                ),
                position(
                    &wallet_account,
                    Holding::fiat(Fiat::Cny, number(WALLET[index])),
                ),
                position(
                    &broker_account,
                    Holding::fiat(Fiat::Usd, number(USD[index])),
                ),
                position(
                    &broker_account,
                    stock("QQQ", 5 + i, (5 + i) * 590, Fiat::Usd),
                ),
                position(&broker_account, stock("0700.HK", 200, 64_000, Fiat::Hkd)),
                position(&broker_account, stock("D05.SI", 100, 3_300, Fiat::Sgd)),
                position(
                    &exchange_account,
                    Holding::crypto(Crypto::Usdt, number(USDT[index])),
                ),
                position(
                    &gold_account,
                    Holding::GoldBar(GoldBar::new(
                        bar_name.as_str(),
                        number(20),
                        Some(number(9_600)),
                    )),
                ),
                position(
                    &gold_account,
                    Holding::GoldBar(GoldBar::new(
                        pendant_name.as_str(),
                        Decimal::new(32, 1),
                        None,
                    )),
                ),
                position(&gold_account, Holding::gold(number(10 + i))),
            ];
            let mut add = |held: bool, account: &str, holding: Holding| {
                if held {
                    positions.push(position(account, holding));
                }
            };
            for deposit in [&term, &matured, &notice] {
                add(
                    deposit.purchase_date().is_some_and(|start| start <= day),
                    &savings_account,
                    Holding::TermDeposit(deposit.clone()),
                );
            }
            add(
                index >= 8,
                &savings_account,
                Holding::Fund(
                    FundPosition::new(
                        "110011",
                        small_cap_name.as_str(),
                        number(10_000),
                        nav * Decimal::new(6, 1),
                    )
                    .with_nav_date(day - Duration::days(1)),
                ),
            );
            add(
                index >= 5,
                &broker_account,
                Holding::fiat(Fiat::Sgd, number(3_000 + 100 * i)),
            );
            // 第 5 期建仓 GLDM，第 7 到 16 期持有 NVDA 后清仓，最近三期买入 BRK-B。
            add(
                index >= 4,
                &broker_account,
                stock("GLDM", 30, 1_950, Fiat::Usd),
            );
            add(
                (6..=15).contains(&index),
                &broker_account,
                stock("NVDA", 12, 1_500, Fiat::Usd),
            );
            add(
                index >= 22,
                &broker_account,
                stock("BRK-B", 4, 1_960, Fiat::Usd),
            );
            add(
                index >= 10,
                &exchange_account,
                Holding::Crypto(
                    CryptoBalance::new(Crypto::Eth, Decimal::new(12, 1))
                        .with_total_cost(number(14_000), Fiat::Cny),
                ),
            );
            add(
                index >= 18,
                &exchange_account,
                Holding::crypto(Crypto::Sol, number(20)),
            );
            add(
                index >= 20,
                &exchange_account,
                Holding::Crypto(
                    CryptoBalance::new(Crypto::Btc, Decimal::new(15, 2))
                        .with_unit_cost(number(62_000), Fiat::Usd),
                ),
            );
            add(
                index >= 3,
                &paypal_account,
                Holding::fiat(Fiat::Usd, number(300 + 20 * i)),
            );
            Snapshot::new(day, positions)
        })
        .collect();

    Ledger::new(accounts, snapshots).expect("the demo ledger is valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_ledger_is_valid_and_ordered() {
        let ledger = ledger();
        assert_eq!(ledger.snapshots().len(), PERIODS);
        assert!(
            ledger
                .snapshots()
                .windows(2)
                .all(|pair| pair[0].date() < pair[1].date())
        );
    }

    #[test]
    fn every_day_of_the_year_gives_a_valid_ledger_ending_last_month() {
        let mut today = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        while today.year() == 2027 {
            let ledger = ledger_at(today);
            let latest = ledger.latest().unwrap().date();
            assert!(
                latest < today && (today - latest).num_days() <= 31,
                "{today}"
            );
            today += Duration::days(1);
        }
    }
}
