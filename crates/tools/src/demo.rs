//! 演示用的工具数据：按「今天」生成，让截图和演示里总有近期到期的东西。
//!
//! 覆盖每种状态：攒钱计划的未开始 / 进行中（领先、落后）/ 已达成 / 未达成，以及引用了
//! 已删除账户的计划；物品的使用中 / 闲置 / 卖出 / 用完、复购、保修将到期、外币价格；
//! 订阅的各个平台、月付 / 年付、自动续费 / 到期为止 / 已结束、绑定信用卡；
//! 信用卡的未出账 / 待填账单 / 待还 / 已还 / 逾期，定期缴费的季付房租（逾期）、月付车位（将结束）和自动扣款的社保，
//! 等额本息的组合房贷、等额本金的车贷和其他贷款；礼金的收礼 / 送礼、现金 / 物品（有无估值）、
//! 已回 / 未回的礼。

use chrono::{Datelike, Duration, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;
use rust_i18n::t;

use crate::add_months;
use crate::data::{Collection, Stored};
use crate::gifts::{Contact, Direction, Gift, Occasion, Present, Relation};
use crate::items::{Item, Purchase, Status as ItemStatus};
use crate::liabilities::{
    Bill, CreditCard, DueRule, Liability, Loan, LoanKind, Payment, PaymentCycle, Recurring,
    Repayment,
};
use crate::savings::{Goal, Plan, Scope};
use crate::subscriptions::{Cycle, Platform, Subscription};

fn number(value: i64) -> Decimal {
    Decimal::from(value)
}

fn stored<T>(id: i64, value: T) -> Stored<T> {
    Stored { id, value }
}

fn purchase(date: NaiveDate, price: i64, quantity: i64) -> Purchase {
    Purchase {
        date,
        price: number(price),
        currency: Fiat::Cny,
        quantity: number(quantity),
    }
}

fn item(
    name: &str,
    purchases: Vec<Purchase>,
    status: ItemStatus,
    warranty_until: Option<NaiveDate>,
) -> Item {
    Item {
        name: name.to_owned(),
        purchases,
        status,
        warranty_until,
        note: None,
    }
}

fn subscription(
    name: &str,
    platform: Platform,
    amount: i64,
    currency: Fiat,
    cycle: Cycle,
    first_charge: NaiveDate,
) -> Subscription {
    Subscription {
        name: name.to_owned(),
        platform,
        amount: number(amount),
        currency,
        cycle,
        first_charge,
        auto_renew: true,
        ended: None,
        payment: None,
        note: None,
    }
}

/// 信用卡：账单日落在 1–28 号，月末也不会跳日。
fn card(name: &str, last4: &str, limit: i64, statement_day: u32, due: DueRule) -> CreditCard {
    CreditCard {
        name: name.to_owned(),
        last4: Some(last4.to_owned()),
        currency: Fiat::Cny,
        limit: number(limit),
        statement_day: statement_day.clamp(1, 28),
        due,
        auto_pay: false,
        bills: Vec::new(),
        note: None,
    }
}

/// 给信用卡补上 `from..=to` 期前的已还账单，让「近 6 期账单」有内容。
fn paid_history(card: &mut CreditCard, latest: NaiveDate, from: i32, to: i32) {
    for back in from..=to {
        let statement = add_months(latest, -back, card.statement_day);
        let amount = number(2_000 + 730 * i64::from(back));
        card.bills.push(Bill {
            statement,
            amount: Some(amount),
            minimum: Some(amount / number(10)),
            paid: Some(Payment {
                date: card.due_of(statement) - Duration::days(2),
                amount: Some(amount),
            }),
        });
    }
}

/// `accounts` 是演示账本里的账户名，攒钱计划从中挑账户。
pub fn collection(today: NaiveDate, accounts: &[&str]) -> Collection {
    let days = |n: i64| today + Duration::days(n);
    let months = |n: i32, date: NaiveDate| add_months(date, n, date.day());
    let account = |index: usize| accounts.get(index).map(|name| (*name).to_owned());
    let savings: Vec<String> = account(0).into_iter().collect();

    let plan = |name: String, start: i32, end: i32, goal: Goal, scope: Scope| Plan {
        name,
        currency: Fiat::Cny,
        start: months(start, today),
        end: months(end, today),
        goal,
        scope,
        note: None,
    };
    let mut car = plan(
        t!("demo.plan.car").into_owned(),
        -5,
        7,
        Goal::Increase(number(100_000)),
        Scope::Accounts(
            accounts
                .iter()
                .take(2)
                .map(|name| (*name).to_owned())
                .collect(),
        ),
    );
    car.note = Some(t!("demo.plan.car_note").into_owned());
    // 第一期储蓄 17.5 万，半年多后攒到 22.6 万：达成。
    let emergency = plan(
        t!("demo.plan.emergency").into_owned(),
        -22,
        -15,
        Goal::Increase(number(30_000)),
        Scope::Accounts(savings.clone()),
    );
    // 期间买了车，储蓄反而少了：未达成。还引用了一个已注销的账户。
    let mut closed = savings.clone();
    closed.push(t!("demo.account.closed").into_owned());
    let travel = plan(
        t!("demo.plan.travel").into_owned(),
        -12,
        -6,
        Goal::Increase(number(50_000)),
        Scope::Accounts(closed),
    );
    let plans = vec![
        stored(1, car),
        stored(
            2,
            plan(
                t!("demo.plan.net_worth").into_owned(),
                -5,
                7,
                Goal::Reach(number(3_000_000)),
                Scope::NetWorth,
            ),
        ),
        stored(
            3,
            plan(
                t!("demo.plan.education").into_owned(),
                1,
                13,
                Goal::Increase(number(60_000)),
                Scope::Accounts(account(5).into_iter().collect()),
            ),
        ),
        stored(4, emergency),
        stored(5, travel),
    ];

    let cat = |i: i64| purchase(days(-30 * i), 89, 1);
    let brush = |i: i64| purchase(days(-75 * i), 120, 4);
    let mut console = item(
        "Nintendo Switch",
        vec![Purchase {
            date: days(-640),
            price: number(299),
            currency: Fiat::Usd,
            quantity: number(1),
        }],
        ItemStatus::InUse,
        Some(days(-275)),
    );
    console.note = Some(t!("demo.item.console_note").into_owned());
    let items = vec![
        stored(
            11,
            item(
                "MacBook Pro 14",
                vec![purchase(days(-400), 12_999, 1)],
                ItemStatus::InUse,
                Some(days(330)),
            ),
        ),
        stored(
            12,
            item(
                "AirPods Pro",
                vec![purchase(days(-300), 1_899, 1)],
                ItemStatus::InUse,
                Some(days(20)),
            ),
        ),
        stored(
            13,
            item(
                &t!("demo.item.vacuum"),
                vec![purchase(days(-700), 3_990, 1)],
                ItemStatus::Idle,
                None,
            ),
        ),
        stored(
            14,
            item(
                &t!("demo.item.chair"),
                vec![purchase(days(-500), 2_480, 1)],
                ItemStatus::InUse,
                None,
            ),
        ),
        stored(
            15,
            item(
                &t!("demo.item.keyboard"),
                vec![purchase(days(-900), 799, 1)],
                ItemStatus::Sold {
                    date: days(-60),
                    price: number(300),
                    currency: Fiat::Cny,
                },
                None,
            ),
        ),
        stored(
            16,
            item(
                &t!("demo.item.jacket"),
                vec![purchase(days(-120), 1_290, 1)],
                ItemStatus::InUse,
                None,
            ),
        ),
        stored(
            17,
            item(
                &t!("demo.item.cat_food"),
                vec![cat(7), cat(6), cat(5), cat(4), cat(3), cat(2), cat(1)],
                ItemStatus::InUse,
                None,
            ),
        ),
        stored(
            18,
            item(
                &t!("demo.item.shoes"),
                vec![purchase(days(-200), 699, 1)],
                ItemStatus::Used { date: days(-10) },
                None,
            ),
        ),
        stored(19, console),
        stored(
            20,
            item(
                &t!("demo.item.brush_heads"),
                vec![brush(4), brush(3), brush(2), brush(1)],
                ItemStatus::InUse,
                None,
            ),
        ),
    ];

    // 信用卡，每张一种状态。ID 先定好，订阅要引用。
    let (due_id, auto_id, paid_id, needs_id, overdue_id) = (41, 42, 43, 44, 45);

    let first = |back_months: i32, day_offset: i64| months(-back_months, days(day_offset));
    let mut icloud = subscription(
        "iCloud+ 200GB",
        Platform::AppStore,
        21,
        Fiat::Cny,
        Cycle::Monthly,
        first(8, 3),
    );
    icloud.payment = Some(due_id);
    let mut password = subscription(
        "1Password",
        Platform::Web,
        36,
        Fiat::Usd,
        Cycle::Yearly,
        first(12, 25),
    );
    // 已关闭续费，到期为止。
    password.close_renewal(today);
    password.payment = Some(auto_id);
    let mut netdisk = subscription(
        &t!("demo.sub.netdisk"),
        Platform::Alipay,
        30,
        Fiat::Cny,
        Cycle::Monthly,
        first(9, 4),
    );
    // 已经结束。
    netdisk.end_on(days(-40));
    let mut video = subscription(
        &t!("demo.sub.video"),
        Platform::WeChat,
        25,
        Fiat::Cny,
        Cycle::Monthly,
        first(6, 1),
    );
    video.payment = Some(paid_id);
    video.note = Some(t!("demo.sub.video_note").into_owned());
    let subscriptions = vec![
        stored(21, icloud),
        stored(
            22,
            subscription(
                "ChatGPT Plus",
                Platform::Web,
                20,
                Fiat::Usd,
                Cycle::Monthly,
                first(5, 10),
            ),
        ),
        stored(23, password),
        stored(
            24,
            subscription(
                "Netflix",
                Platform::Web,
                68,
                Fiat::Cny,
                Cycle::Monthly,
                first(10, -12),
            ),
        ),
        stored(
            25,
            subscription(
                "Apple Music",
                Platform::AppStore,
                11,
                Fiat::Cny,
                Cycle::Monthly,
                first(14, 5),
            ),
        ),
        stored(
            26,
            subscription(
                "Notion",
                Platform::Web,
                10,
                Fiat::Usd,
                Cycle::Monthly,
                first(3, -20),
            ),
        ),
        stored(27, video),
        stored(
            28,
            subscription(
                "Google One",
                Platform::GooglePlay,
                20,
                Fiat::Usd,
                Cycle::Yearly,
                first(7, 18),
            ),
        ),
        stored(
            29,
            subscription(
                "Steam Deck Cloud",
                Platform::Steam,
                5,
                Fiat::Usd,
                Cycle::Monthly,
                first(2, 6),
            ),
        ),
        stored(
            30,
            subscription(
                "Nintendo Switch Online",
                Platform::Other("Nintendo eShop".to_owned()),
                20,
                Fiat::Usd,
                Cycle::Yearly,
                first(11, -3),
            ),
        ),
        stored(31, netdisk),
    ];

    // 待还：账单十来天前出，二十天内还。
    let mut due_card = card(
        &t!("demo.card.first"),
        "8812",
        50_000,
        days(-10).day(),
        DueRule::AfterStatement(20),
    );
    let latest = due_card.latest_statement(today);
    paid_history(&mut due_card, latest, 1, 5);
    due_card.bills.push(Bill {
        statement: latest,
        amount: Some(number(6_320)),
        minimum: Some(number(632)),
        paid: None,
    });
    // 未出账：账单日在几天后，自动还款（月末几天账单日已过，会显示待填账单）。
    let mut auto_card = card(
        &t!("demo.card.second"),
        "3301",
        80_000,
        today.day() + 5,
        DueRule::AfterStatement(18),
    );
    auto_card.auto_pay = true;
    let latest = auto_card.latest_statement(today);
    for back in 0..3 {
        let statement = add_months(latest, -back, auto_card.statement_day);
        // 只留已经自动扣过款的账单。
        if auto_card.due_of(statement) > today {
            continue;
        }
        auto_card.bills.push(Bill {
            statement,
            amount: Some(number(3_100 + 400 * i64::from(back))),
            minimum: None,
            paid: None,
        });
    }
    // 已还：本期账单已填并标记还款。
    let mut paid_card = card(
        &t!("demo.card.third"),
        "6620",
        30_000,
        days(-8).day(),
        DueRule::FixedDay(days(-8).day().clamp(1, 28)),
    );
    let latest = paid_card.latest_statement(today);
    paid_history(&mut paid_card, latest, 1, 3);
    paid_card.bills.push(Bill {
        statement: latest,
        amount: Some(number(1_480)),
        minimum: Some(number(148)),
        paid: Some(Payment {
            date: days(-1),
            amount: Some(number(1_480)),
        }),
    });
    // 待填账单：账单日刚过，还没填金额。
    let mut needs_card = card(
        &t!("demo.card.fourth"),
        "1057",
        60_000,
        today.day().saturating_sub(2).max(1),
        DueRule::FixedDay(25),
    );
    let latest = needs_card.latest_statement(today);
    paid_history(&mut needs_card, latest, 1, 4);
    // 逾期：上一期账单没还，早过了还款日。
    let mut overdue_card = card(
        &t!("demo.card.fifth"),
        "4490",
        20_000,
        days(-5).day(),
        DueRule::AfterStatement(10),
    );
    let latest = overdue_card.latest_statement(today);
    paid_history(&mut overdue_card, latest, 2, 4);
    overdue_card.bills.push(Bill {
        statement: add_months(latest, -1, overdue_card.statement_day),
        amount: Some(number(2_860)),
        minimum: Some(number(286)),
        paid: None,
    });

    // 房租：季付，上一期两天前到期、还没付。
    let lease_start = add_months(days(-2), -6, days(-2).day());
    let mut recurring = Recurring {
        name: t!("demo.rent").into_owned(),
        currency: Fiat::Cny,
        amount: number(15_600),
        cycle: PaymentCycle::Quarterly,
        pay_day: lease_start.day(),
        start: lease_start,
        end: Some(add_months(lease_start, 18, lease_start.day())),
        deposit: Some(number(5_200)),
        auto_pay: false,
        payments: Vec::new(),
        note: None,
    };
    for index in 0..2 {
        let date = recurring.pay_date(index);
        recurring.payments.push(Payment {
            date,
            amount: Some(recurring.amount),
        });
    }
    // 车位：月付、自动扣款，25 天后结束。
    let parking_start = months(-11, days(25));
    let parking = Recurring {
        name: t!("demo.parking").into_owned(),
        currency: Fiat::Cny,
        amount: number(600),
        cycle: PaymentCycle::Monthly,
        pay_day: parking_start.day(),
        start: parking_start,
        end: Some(days(25)),
        deposit: None,
        auto_pay: true,
        payments: Vec::new(),
        note: None,
    };
    // 社保：灵活就业按月自动扣缴，没有结束日。
    let insurance_start = months(-20, days(12));
    let insurance = Recurring {
        name: t!("demo.social_insurance").into_owned(),
        currency: Fiat::Cny,
        amount: number(1_850),
        cycle: PaymentCycle::Monthly,
        pay_day: insurance_start.day(),
        start: insurance_start,
        end: None,
        deposit: None,
        auto_pay: true,
        payments: Vec::new(),
        note: None,
    };

    // 组合贷：商贷 + 公积金，第 37 期刚付过。
    let first_payment = add_months(days(10), -36, days(10).day());
    let mortgage = |name: String, principal: i64, rate: i64| Loan {
        name,
        kind: LoanKind::Mortgage,
        group: Some(t!("demo.loan.group").into_owned()),
        currency: Fiat::Cny,
        principal: number(principal),
        annual_rate: Decimal::new(rate, 2),
        months: 360,
        method: Repayment::EqualInstallment,
        first_payment,
        note: None,
    };
    // 车贷：等额本金三年，和账本里那笔大额支出同时买的车。
    let car_loan = Loan {
        name: t!("demo.loan.car").into_owned(),
        kind: LoanKind::Car,
        group: None,
        currency: Fiat::Cny,
        principal: number(120_000),
        annual_rate: Decimal::new(350, 2),
        months: 36,
        method: Repayment::EqualPrincipal,
        first_payment: months(-10, days(3)),
        note: None,
    };
    let mut renovation = Loan {
        name: t!("demo.loan.renovation").into_owned(),
        kind: LoanKind::Other,
        group: None,
        currency: Fiat::Cny,
        principal: number(50_000),
        annual_rate: Decimal::new(420, 2),
        months: 24,
        method: Repayment::EqualInstallment,
        first_payment: months(-4, days(-6)),
        note: None,
    };
    renovation.note = Some(t!("demo.loan.renovation_note").into_owned());

    let liabilities = vec![
        stored(due_id, Liability::CreditCard(due_card)),
        stored(auto_id, Liability::CreditCard(auto_card)),
        stored(paid_id, Liability::CreditCard(paid_card)),
        stored(needs_id, Liability::CreditCard(needs_card)),
        stored(overdue_id, Liability::CreditCard(overdue_card)),
        stored(46, Liability::Recurring(recurring)),
        stored(47, Liability::Recurring(parking)),
        stored(
            48,
            Liability::Loan(mortgage(
                t!("demo.loan.commercial").into_owned(),
                1_200_000,
                310,
            )),
        ),
        stored(
            49,
            Liability::Loan(mortgage(
                t!("demo.loan.provident").into_owned(),
                400_000,
                260,
            )),
        ),
        stored(50, Liability::Loan(car_loan)),
        stored(51, Liability::Loan(renovation)),
        stored(52, Liability::Recurring(insurance)),
    ];

    let (contacts, gifts) = gifts(today);
    Collection {
        plans,
        items,
        subscriptions,
        liabilities,
        contacts,
        gifts,
    }
}

/// 礼金：一年多前办婚礼收的礼，之后陆续回礼，还有几笔没回。
fn gifts(today: NaiveDate) -> (Vec<Stored<Contact>>, Vec<Stored<Gift>>) {
    let months = |n: i32| add_months(today, n, today.day());
    let people = [
        ("demo.contact.cousin", Relation::Family),
        ("demo.contact.roommate", Relation::Classmate),
        ("demo.contact.colleague", Relation::Colleague),
        ("demo.contact.neighbor", Relation::Neighbor),
        ("demo.contact.friend", Relation::Friend),
        ("demo.contact.aunt", Relation::Family),
    ];
    let contacts: Vec<Stored<Contact>> = people
        .iter()
        .enumerate()
        .map(|(index, (key, relation))| {
            stored(
                60 + index as i64,
                Contact {
                    name: t!(*key).into_owned(),
                    relation: *relation,
                    note: None,
                },
            )
        })
        .collect();
    let [cousin, roommate, colleague, neighbor, friend, aunt] = [60, 61, 62, 63, 64, 65];
    let cash = |amount: i64| Present::Cash {
        amount: number(amount),
        currency: Fiat::Cny,
    };
    let goods = |key: &str, value: Option<i64>| Present::Goods {
        name: t!(key).into_owned(),
        value: value.map(number),
        currency: Fiat::Cny,
    };
    let wedding = months(-14);
    let ours = Some(t!("demo.gift.our_wedding").into_owned());
    let entry = |direction: Direction,
                 date: NaiveDate,
                 occasion: Occasion,
                 title: Option<String>,
                 contact: i64,
                 present: Present| Gift {
        direction,
        date,
        occasion,
        title,
        contact,
        present,
        note: None,
    };
    use Direction::{Given, Received};
    let mut list = vec![
        entry(
            Received,
            wedding,
            Occasion::Wedding,
            ours.clone(),
            cousin,
            cash(2000),
        ),
        entry(
            Received,
            wedding,
            Occasion::Wedding,
            ours.clone(),
            roommate,
            cash(1000),
        ),
        entry(
            Received,
            wedding,
            Occasion::Wedding,
            ours.clone(),
            colleague,
            cash(600),
        ),
        entry(
            Received,
            wedding,
            Occasion::Wedding,
            ours.clone(),
            neighbor,
            goods("demo.gift.gift_box", None),
        ),
        entry(
            Received,
            wedding,
            Occasion::Wedding,
            ours.clone(),
            friend,
            cash(1000),
        ),
        entry(Received, wedding, Occasion::Wedding, ours, aunt, cash(3000)),
        entry(
            Given,
            months(-10),
            Occasion::Festival,
            Some(t!("demo.gift.new_year").into_owned()),
            aunt,
            cash(500),
        ),
        entry(
            Given,
            months(-5),
            Occasion::Wedding,
            Some(t!("demo.gift.colleague_wedding").into_owned()),
            colleague,
            cash(800),
        ),
        entry(
            Given,
            months(-3),
            Occasion::Visit,
            Some(t!("demo.gift.hospital").into_owned()),
            neighbor,
            cash(300),
        ),
        entry(
            Given,
            months(-2),
            Occasion::Baby,
            Some(t!("demo.gift.baby").into_owned()),
            roommate,
            cash(1000),
        ),
        entry(
            Given,
            today - Duration::days(40),
            Occasion::Birthday,
            None,
            friend,
            goods("demo.gift.perfume", Some(650)),
        ),
        entry(
            Given,
            today - Duration::days(20),
            Occasion::Housewarming,
            Some(t!("demo.gift.housewarming").into_owned()),
            cousin,
            goods("demo.gift.robot_vacuum", Some(1999)),
        ),
    ];
    list[1].note = Some(t!("demo.gift.roommate_note").into_owned());
    let gifts = list
        .into_iter()
        .enumerate()
        .map(|(index, gift)| stored(70 + index as i64, gift))
        .collect();
    (contacts, gifts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::liabilities::CardStatus;
    use crate::subscriptions::State;

    fn cards(data: &Collection) -> Vec<CreditCard> {
        data.liabilities
            .iter()
            .filter_map(|stored| match &stored.value {
                Liability::CreditCard(card) => Some(card.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_day_of_the_year_shows_each_card_state_and_valid_data() {
        let mut today = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        while today.year() == 2027 {
            let data = collection(today, &["a", "b", "c", "d", "e", "f"]);
            for plan in &data.plans {
                plan.value.validate().unwrap();
            }
            for item in &data.items {
                item.value.validate().unwrap();
            }
            for subscription in &data.subscriptions {
                subscription.value.validate().unwrap();
            }
            for liability in &data.liabilities {
                liability.value.validate().unwrap();
            }
            for contact in &data.contacts {
                contact.value.validate().unwrap();
            }
            for gift in &data.gifts {
                gift.value.validate().unwrap();
                assert!(gift.value.date <= today, "{today}");
                assert!(data.contact(gift.value.contact).is_some());
            }
            let states: Vec<CardStatus> = cards(&data)
                .iter()
                .map(|card| card.state(today).status)
                .collect();
            let expected_auto = if today.day() >= 28 {
                CardStatus::NeedsBill
            } else {
                CardStatus::NotBilled
            };
            assert_eq!(
                states,
                [
                    CardStatus::Due,
                    expected_auto,
                    CardStatus::Paid,
                    CardStatus::NeedsBill,
                    CardStatus::Overdue,
                ],
                "{today}"
            );
            let subscription_states: Vec<State> = data
                .subscriptions
                .iter()
                .map(|stored| stored.value.state(today))
                .collect();
            assert!(subscription_states.contains(&State::Renewing), "{today}");
            assert!(
                subscription_states
                    .iter()
                    .any(|state| matches!(state, State::Ending(_))),
                "{today}"
            );
            assert!(subscription_states.contains(&State::Ended), "{today}");
            today += Duration::days(1);
        }
    }
}
