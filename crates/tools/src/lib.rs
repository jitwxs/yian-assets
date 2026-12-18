//! 小工具：攒钱计划、物品、订阅、负债、礼金，以及由它们派生的通知。
//!
//! 纯计算，不碰界面和存储：所有函数把 `today` 作为参数传入。
//! 每个条目的金额按录入时的币种保存，汇总折算由调用方提供汇率。

rust_i18n::i18n!("locales", fallback = "en");

mod cash_flow;
mod data;
pub mod demo;
mod gifts;
mod items;
mod liabilities;
mod notices;
mod savings;
mod subscriptions;

pub use cash_flow::{CashKind, CashMovement, CashSource, cash_movements};
pub use data::{Collection, Data, Stored};
pub use gifts::{
    Balance, Contact, Direction, Event, Gift, Period, Present, Relation, Totals, balances, events,
    occasions, returned, totals,
};
pub use items::{Cost, Item, Purchase, Repurchase, Status as ItemStatus};
pub use liabilities::{
    Bill, CardState, CardStatus, CreditCard, Due, DueKind, DueRule, Installment, Liability, Loan,
    LoanKind, Payment, PaymentCycle, Recurring, Repayment,
};
pub use notices::{
    Candidate, Notice, NoticeKind, TermDue, apply, candidates, sources, sync, unresolved_count,
};
pub use savings::{Goal, Plan, Progress, Scope, Status as PlanStatus};
pub use subscriptions::{Cycle, Platform, State as SubscriptionState, Subscription};

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use rust_i18n::t;

/// 金额、数量的绝对值不能超过账本的上限（一万亿），否则计算可能溢出。
pub(crate) fn within_limit(value: Decimal, what: &str) -> Result<(), String> {
    if value.abs() > ledger::MAX_VALUE {
        Err(t!("field.too_large", what = what).into_owned())
    } else {
        Ok(())
    }
}

/// 某月的天数。
pub(crate) fn days_in_month(year: i32, month: u32) -> u32 {
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("a valid month");
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .expect("a valid month");
    (next - first).num_days() as u32
}

/// 某年某月的第 `day` 日；当月没有这一天时取月末。
pub fn clamp_day(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day.clamp(1, days_in_month(year, month)))
        .expect("a clamped day is valid")
}

/// `date` 之后（前）`months` 个月，日取 `anchor_day`，当月没有则取月末。
pub fn add_months(date: NaiveDate, months: i32, anchor_day: u32) -> NaiveDate {
    let index = date.year() * 12 + date.month0() as i32 + months;
    clamp_day(
        index.div_euclid(12),
        index.rem_euclid(12) as u32 + 1,
        anchor_day,
    )
}

/// 一个月按 30.4375 天折算。
pub(crate) fn days_per_month() -> Decimal {
    Decimal::new(304375, 4)
}
