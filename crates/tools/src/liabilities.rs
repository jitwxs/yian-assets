//! 负债：信用卡、定期缴费、贷款。独立记录，不改账本。

use chrono::{Datelike, Duration, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::{add_months, clamp_day};

// ---------------------------------------------------------------- 信用卡

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DueRule {
    /// 每月固定还款日。
    FixedDay(u32),
    /// 账单日后 N 天。
    AfterStatement(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub date: NaiveDate,
    /// 没填账单就标记已还时为空。
    #[serde(default)]
    pub amount: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bill {
    /// 这一期的账单日。
    pub statement: NaiveDate,
    /// 账单金额。没填账单、直接标记已还的一期为空。
    #[serde(default)]
    pub amount: Option<Decimal>,
    #[serde(default)]
    pub minimum: Option<Decimal>,
    #[serde(default)]
    pub paid: Option<Payment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditCard {
    pub name: String,
    #[serde(default)]
    pub last4: Option<String>,
    pub currency: Fiat,
    pub limit: Decimal,
    /// 账单日 1–31。
    pub statement_day: u32,
    pub due: DueRule,
    pub auto_pay: bool,
    #[serde(default)]
    pub bills: Vec<Bill>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStatus {
    /// 还没到本月账单日。
    NotBilled,
    /// 已过账单日，本期账单还没填。
    NeedsBill,
    Due,
    Paid,
    Overdue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardState {
    pub status: CardStatus,
    /// 当前关注的这一期的账单日和还款日。
    pub statement: NaiveDate,
    pub due: NaiveDate,
    /// 待还金额；没有待还时为 0。
    pub owed: Decimal,
}

impl CreditCard {
    fn this_month_statement(&self, today: NaiveDate) -> NaiveDate {
        clamp_day(today.year(), today.month(), self.statement_day)
    }

    /// 不晚于 `today` 的最近一个账单日。
    pub fn latest_statement(&self, today: NaiveDate) -> NaiveDate {
        let this_month = self.this_month_statement(today);
        if this_month <= today {
            this_month
        } else {
            add_months(this_month, -1, self.statement_day)
        }
    }

    /// 晚于 `today` 的第一个账单日。
    pub fn next_statement(&self, today: NaiveDate) -> NaiveDate {
        let latest = self.latest_statement(today);
        add_months(latest, 1, self.statement_day)
    }

    /// 某个账单日对应的还款日。
    pub fn due_of(&self, statement: NaiveDate) -> NaiveDate {
        match self.due {
            DueRule::AfterStatement(days) => statement + Duration::days(i64::from(days)),
            DueRule::FixedDay(day) => {
                let same_month = clamp_day(statement.year(), statement.month(), day);
                if same_month > statement {
                    same_month
                } else {
                    add_months(statement, 1, day)
                }
            }
        }
    }

    pub fn bill_for(&self, statement: NaiveDate) -> Option<&Bill> {
        self.bills.iter().find(|bill| bill.statement == statement)
    }

    /// 已还：标记过，或自动还款且已到还款日。
    pub fn is_settled(&self, bill: &Bill, today: NaiveDate) -> bool {
        bill.paid.is_some() || (self.auto_pay && today >= self.due_of(bill.statement))
    }

    fn outstanding(&self, today: NaiveDate) -> Option<&Bill> {
        self.bills
            .iter()
            .filter(|bill| !self.is_settled(bill, today))
            .max_by_key(|bill| bill.statement)
    }

    pub fn state(&self, today: NaiveDate) -> CardState {
        if let Some(bill) = self.outstanding(today) {
            let due = self.due_of(bill.statement);
            return CardState {
                status: if today > due {
                    CardStatus::Overdue
                } else {
                    CardStatus::Due
                },
                statement: bill.statement,
                due,
                owed: bill.amount.unwrap_or_default(),
            };
        }
        let this_month = self.this_month_statement(today);
        let latest = self.latest_statement(today);
        let (status, statement) = if today >= this_month {
            match self.bill_for(this_month) {
                Some(_) => (CardStatus::Paid, this_month),
                None => (CardStatus::NeedsBill, this_month),
            }
        } else if self
            .bill_for(latest)
            .is_some_and(|bill| bill.paid.is_some())
        {
            (CardStatus::Paid, latest)
        } else {
            (CardStatus::NotBilled, this_month)
        };
        CardState {
            status,
            statement,
            due: self.due_of(statement),
            owed: Decimal::ZERO,
        }
    }

    /// 额度使用率（0–1，可超过 1）。
    pub fn utilisation(&self, today: NaiveDate) -> Decimal {
        if self.limit <= Decimal::ZERO {
            return Decimal::ZERO;
        }
        self.state(today).owed / self.limit
    }

    /// 今天刷卡最晚要在哪天还：账单日前（含）刷的记入本期，之后记入下期。
    pub fn swipe_deadline(&self, today: NaiveDate) -> NaiveDate {
        let this_month = self.this_month_statement(today);
        if today <= this_month {
            self.due_of(this_month)
        } else {
            self.due_of(self.next_statement(today))
        }
    }

    /// 今天刷卡的免息天数。
    pub fn grace_days(&self, today: NaiveDate) -> i64 {
        (self.swipe_deadline(today) - today).num_days()
    }

    /// 填写（或更新）一期账单。
    pub fn set_bill(&mut self, statement: NaiveDate, amount: Decimal, minimum: Option<Decimal>) {
        match self
            .bills
            .iter_mut()
            .find(|bill| bill.statement == statement)
        {
            Some(bill) => {
                bill.amount = Some(amount);
                bill.minimum = minimum;
                if let Some(paid) = &mut bill.paid {
                    paid.amount.get_or_insert(amount);
                }
            }
            None => self.bills.push(Bill {
                statement,
                amount: Some(amount),
                minimum,
                paid: None,
            }),
        }
        self.bills.sort_by_key(|bill| bill.statement);
    }

    /// 能标记已还的一期：有未还的账单就是最近那期；
    /// 非自动还款的卡没填账单也行，取最近一个已过的账单日（不论这期有没有消费）。
    pub fn payable_statement(&self, today: NaiveDate) -> Option<NaiveDate> {
        if let Some(bill) = self.outstanding(today) {
            return Some(bill.statement);
        }
        if self.auto_pay {
            return None;
        }
        let latest = self.latest_statement(today);
        self.bill_for(latest)
            .is_none_or(|bill| !self.is_settled(bill, today))
            .then_some(latest)
    }

    /// 把能标记的那一期标记为已还，见 [`Self::payable_statement`]。
    pub fn mark_paid(&mut self, today: NaiveDate) -> bool {
        self.payable_statement(today)
            .is_some_and(|statement| self.settle(statement, today))
    }

    /// 把还款日为 `due` 的那一期标记为已还。账单日还没到的不行。
    pub fn settle_due(&mut self, due: NaiveDate, today: NaiveDate) -> bool {
        let statement = self
            .bills
            .iter()
            .map(|bill| bill.statement)
            .chain([self.latest_statement(today)])
            .find(|statement| self.due_of(*statement) == due);
        statement.is_some_and(|statement| self.settle(statement, today))
    }

    fn settle(&mut self, statement: NaiveDate, today: NaiveDate) -> bool {
        if statement > today {
            return false;
        }
        match self
            .bills
            .iter_mut()
            .find(|bill| bill.statement == statement)
        {
            Some(bill) if bill.paid.is_some() => return false,
            Some(bill) => {
                bill.paid = Some(Payment {
                    date: today,
                    amount: bill.amount,
                });
            }
            None => self.bills.push(Bill {
                statement,
                amount: None,
                minimum: None,
                paid: Some(Payment {
                    date: today,
                    amount: None,
                }),
            }),
        }
        self.bills.sort_by_key(|bill| bill.statement);
        true
    }

    fn dues(&self, today: NaiveDate) -> Vec<Due> {
        let mut statements: Vec<NaiveDate> = self
            .bills
            .iter()
            .filter(|bill| !self.is_settled(bill, today))
            .map(|bill| bill.statement)
            .collect();
        for statement in [self.latest_statement(today), self.next_statement(today)] {
            if !statements.contains(&statement) {
                statements.push(statement);
            }
        }
        statements.sort();
        statements
            .into_iter()
            .map(|statement| {
                let bill = self.bill_for(statement);
                let settled = bill.is_some_and(|bill| self.is_settled(bill, today))
                    || (self.auto_pay && today >= self.due_of(statement));
                Due {
                    date: self.due_of(statement),
                    amount: bill.and_then(|bill| bill.amount),
                    currency: self.currency,
                    kind: DueKind::Card,
                    settled,
                    auto: self.auto_pay,
                    // 已出账（账单日已过）就能标记，不要求先填账单。
                    markable: !settled && statement <= today && (!self.auto_pay || bill.is_some()),
                }
            })
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("card.name_required").into_owned());
        }
        if self.limit < Decimal::ZERO {
            return Err(t!("card.limit_negative").into_owned());
        }
        crate::within_limit(self.limit, &t!("field.limit"))?;
        for bill in &self.bills {
            if let Some(amount) = bill.amount {
                crate::within_limit(amount, &t!("field.bill_amount"))?;
            }
            if let Some(minimum) = bill.minimum {
                crate::within_limit(minimum, &t!("field.minimum_payment"))?;
            }
            if let Some(amount) = bill.paid.as_ref().and_then(|paid| paid.amount) {
                crate::within_limit(amount, &t!("field.payment_amount"))?;
            }
        }
        if !(1..=31).contains(&self.statement_day) {
            return Err(t!("card.statement_day").into_owned());
        }
        match self.due {
            DueRule::FixedDay(day) if !(1..=31).contains(&day) => {
                Err(t!("card.due_day").into_owned())
            }
            DueRule::AfterStatement(days) if days == 0 || days > 60 => {
                Err(t!("card.due_after").into_owned())
            }
            _ => Ok(()),
        }
    }
}

// ---------------------------------------------------------------- 定期缴费

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentCycle {
    Monthly,
    Quarterly,
    HalfYearly,
    Yearly,
}

impl PaymentCycle {
    pub const ALL: [PaymentCycle; 4] = [
        Self::Monthly,
        Self::Quarterly,
        Self::HalfYearly,
        Self::Yearly,
    ];

    pub fn months(self) -> i32 {
        match self {
            Self::Monthly => 1,
            Self::Quarterly => 3,
            Self::HalfYearly => 6,
            Self::Yearly => 12,
        }
    }

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Monthly => t!("cycle.monthly"),
            Self::Quarterly => t!("cycle.quarterly"),
            Self::HalfYearly => t!("cycle.half_yearly"),
            Self::Yearly => t!("cycle.yearly"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurring {
    pub name: String,
    pub currency: Fiat,
    /// 每次付的金额（季付即三个月总额）。
    pub amount: Decimal,
    pub cycle: PaymentCycle,
    pub pay_day: u32,
    /// 第一期所在的月份从这天算起；存储里沿用房租时代的字段名。
    #[serde(rename = "lease_start")]
    pub start: NaiveDate,
    #[serde(default, rename = "lease_end")]
    pub end: Option<NaiveDate>,
    /// 押金，只展示，不计入负债。
    #[serde(default)]
    pub deposit: Option<Decimal>,
    pub auto_pay: bool,
    #[serde(default)]
    pub payments: Vec<Payment>,
    #[serde(default)]
    pub note: Option<String>,
}

impl Recurring {
    /// 第 `index` 次付款日；`index` 可为负数（开始日之前）。
    pub fn pay_date(&self, index: i32) -> NaiveDate {
        let anchor = clamp_day(self.start.year(), self.start.month(), 1);
        add_months(anchor, self.cycle.months() * index, self.pay_day)
    }

    fn exists(&self, index: i32) -> bool {
        index >= 0 && self.end.is_none_or(|end| self.pay_date(index) <= end)
    }

    /// 第一个不早于 `today` 的付款序号。
    fn next_index(&self, today: NaiveDate) -> Option<i32> {
        let index = (0..5_000)
            .find(|index| self.pay_date(*index) >= today)
            .unwrap_or(5_000);
        self.exists(index).then_some(index)
    }

    pub fn next_payment(&self, today: NaiveDate) -> Option<NaiveDate> {
        self.next_index(today).map(|index| self.pay_date(index))
    }

    /// 第 `index` 期是否已付：自动扣款且已到付款日，或有付款落在 (上期付款日, 本期付款日]。
    pub fn is_paid(&self, index: i32, today: NaiveDate) -> bool {
        let date = self.pay_date(index);
        if self.auto_pay && today >= date {
            return true;
        }
        let previous = self.pay_date(index - 1);
        self.payments
            .iter()
            .any(|payment| payment.date > previous && payment.date <= date)
    }

    /// 月均。
    pub fn per_month(&self) -> Decimal {
        self.amount / Decimal::from(self.cycle.months())
    }

    /// 把 `index` 期标记为已付。晚付的记在到期日，保证落进这一期的区间。
    pub fn mark_paid(&mut self, index: i32, today: NaiveDate) {
        let date = self.pay_date(index);
        self.payments.push(Payment {
            date: today.min(date),
            amount: Some(self.amount),
        });
        self.payments.sort_by_key(|payment| payment.date);
    }

    /// 最近要处理的一期：先看未付的逾期期，再看下一期。
    fn dues(&self, today: NaiveDate) -> Vec<Due> {
        let Some(next) = self.next_index(today) else {
            // 已过结束日：只留最后一期。
            let last = (0..5_000).rfind(|index| self.exists(*index));
            return last
                .map(|index| vec![self.due(index, today)])
                .unwrap_or_default();
        };
        [next - 1, next]
            .into_iter()
            .filter(|index| self.exists(*index))
            .map(|index| self.due(index, today))
            .collect()
    }

    fn due(&self, index: i32, today: NaiveDate) -> Due {
        Due {
            date: self.pay_date(index),
            amount: Some(self.amount),
            currency: self.currency,
            kind: DueKind::Recurring,
            settled: self.is_paid(index, today),
            auto: self.auto_pay,
            markable: !self.auto_pay && !self.is_paid(index, today),
        }
    }

    /// 序号：不早于 `today` 的下一期。
    pub fn next_period(&self, today: NaiveDate) -> Option<i32> {
        self.next_index(today)
    }

    /// 最近一期未付的逾期期（30 天内）。
    pub fn overdue_period(&self, today: NaiveDate) -> Option<i32> {
        let next = self.next_index(today).unwrap_or(5_000);
        let previous = next - 1;
        (self.exists(previous) && !self.is_paid(previous, today)).then_some(previous)
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("liability.name_required").into_owned());
        }
        crate::within_limit(self.amount, &t!("field.period_amount"))?;
        if let Some(deposit) = self.deposit {
            crate::within_limit(deposit, &t!("field.deposit"))?;
        }
        if self.amount <= Decimal::ZERO {
            return Err(t!("liability.amount_positive").into_owned());
        }
        if !(1..=31).contains(&self.pay_day) {
            return Err(t!("rent.pay_day").into_owned());
        }
        if self.end.is_some_and(|end| end < self.start) {
            return Err(t!("rent.end_before_start").into_owned());
        }
        if self.deposit.is_some_and(|deposit| deposit < Decimal::ZERO) {
            return Err(t!("rent.deposit_negative").into_owned());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- 贷款

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanKind {
    Mortgage,
    Car,
    Other,
}

impl LoanKind {
    pub const ALL: [LoanKind; 3] = [Self::Mortgage, Self::Car, Self::Other];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Mortgage => t!("loan.mortgage"),
            Self::Car => t!("loan.car"),
            Self::Other => t!("loan.other"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repayment {
    EqualInstallment,
    EqualPrincipal,
}

impl Repayment {
    pub const ALL: [Repayment; 2] = [Self::EqualInstallment, Self::EqualPrincipal];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::EqualInstallment => t!("repayment.equal_installment"),
            Self::EqualPrincipal => t!("repayment.equal_principal"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loan {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: LoanKind,
    /// 组合贷用同一组名。
    #[serde(default)]
    pub group: Option<String>,
    pub currency: Fiat,
    pub principal: Decimal,
    /// 年利率百分数，如 3.10。
    pub annual_rate: Decimal,
    pub months: u32,
    pub method: Repayment,
    /// 以后每月同日，小月取月末。
    pub first_payment: NaiveDate,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installment {
    pub index: u32,
    pub date: NaiveDate,
    pub payment: Decimal,
    pub principal: Decimal,
    pub interest: Decimal,
    /// 还完这一期后的剩余本金。
    pub balance: Decimal,
}

fn power(base: Decimal, exponent: u32) -> Decimal {
    (0..exponent).fold(Decimal::ONE, |acc, _| acc * base)
}

impl Loan {
    fn monthly_rate(&self) -> Decimal {
        self.annual_rate / Decimal::from(1200)
    }

    /// 等额本息的月供，未取整。
    fn level_payment_exact(&self) -> Decimal {
        let rate = self.monthly_rate();
        if rate.is_zero() {
            return self.principal / Decimal::from(self.months);
        }
        // 等价于 本金 × r × g / (g − 1)，g = (1 + r)^n。先除掉 g，免得乘出超大的中间值。
        let growth = power(Decimal::ONE + rate, self.months);
        self.principal * rate / (Decimal::ONE - Decimal::ONE / growth)
    }

    /// 总利息：等额本息按未取整的月供算，等额本金按公式算。
    pub fn total_interest(&self) -> Decimal {
        match self.method {
            Repayment::EqualInstallment => {
                (self.level_payment_exact() * Decimal::from(self.months) - self.principal)
                    .round_dp(2)
            }
            Repayment::EqualPrincipal => {
                (self.principal * self.monthly_rate() * Decimal::from(self.months + 1)
                    / Decimal::from(2))
                .round_dp(2)
            }
        }
    }

    pub fn payment_date(&self, index: u32) -> NaiveDate {
        add_months(
            self.first_payment,
            index as i32 - 1,
            self.first_payment.day(),
        )
    }

    /// 第一期的月供（等额本金逐月递减）。
    pub fn first_payment_amount(&self) -> Decimal {
        self.schedule()
            .first()
            .map_or(Decimal::ZERO, |row| row.payment)
    }

    /// 还款计划。金额按分四舍五入，最后一期吸收尾差，本金合计恰好等于本金。
    pub fn schedule(&self) -> Vec<Installment> {
        let rate = self.monthly_rate();
        let months = self.months;
        let level = self.level_payment_exact().round_dp(2);
        let base_principal = (self.principal / Decimal::from(months.max(1))).round_dp(2);
        let mut balance = self.principal;
        (1..=months)
            .map(|index| {
                let interest = (balance * rate).round_dp(2);
                let principal = if index == months {
                    balance
                } else {
                    match self.method {
                        Repayment::EqualInstallment => level - interest,
                        Repayment::EqualPrincipal => base_principal,
                    }
                };
                balance -= principal;
                Installment {
                    index,
                    date: self.payment_date(index),
                    payment: principal + interest,
                    principal,
                    interest,
                    balance,
                }
            })
            .collect()
    }

    /// 已还期数：还款日不晚于 `today` 的期数（视为按时自动扣款）。
    pub fn paid_periods(&self, today: NaiveDate) -> u32 {
        (1..=self.months)
            .take_while(|index| self.payment_date(*index) <= today)
            .count() as u32
    }

    pub fn remaining_principal(&self, today: NaiveDate) -> Decimal {
        let paid = self.paid_periods(today);
        if paid == 0 {
            return self.principal;
        }
        self.schedule()[paid as usize - 1].balance
    }

    pub fn maturity(&self) -> NaiveDate {
        self.payment_date(self.months.max(1))
    }

    fn dues(&self, today: NaiveDate) -> Vec<Due> {
        let paid = self.paid_periods(today);
        let schedule = self.schedule();
        let mut rows = Vec::new();
        if paid > 0 {
            rows.push(schedule[paid as usize - 1]);
        }
        if let Some(next) = schedule.get(paid as usize) {
            rows.push(*next);
        }
        rows.into_iter()
            .map(|row| Due {
                date: row.date,
                amount: Some(row.payment),
                currency: self.currency,
                kind: DueKind::Loan,
                settled: row.date < today,
                auto: true,
                markable: false,
            })
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("liability.name_required").into_owned());
        }
        crate::within_limit(self.principal, &t!("field.principal"))?;
        if self.principal <= Decimal::ZERO {
            return Err(t!("loan.principal_positive").into_owned());
        }
        if self.annual_rate < Decimal::ZERO || self.annual_rate > Decimal::from(100) {
            return Err(t!("loan.rate_range").into_owned());
        }
        if self.months == 0 || self.months > 600 {
            return Err(t!("loan.months_range").into_owned());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- 汇总

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueKind {
    Card,
    Recurring,
    Loan,
}

/// 一次要还的事项。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    pub date: NaiveDate,
    /// 信用卡账单没填时为空。
    pub amount: Option<Decimal>,
    pub currency: Fiat,
    pub kind: DueKind,
    /// 已还 / 已付。
    pub settled: bool,
    /// 自动扣款。
    pub auto: bool,
    /// 可以手动标记已还 / 已付。
    pub markable: bool,
}

impl Due {
    /// 逾期：没处理、不是自动扣款，且已过还款日。
    pub fn overdue(&self, today: NaiveDate) -> bool {
        !self.settled && !self.auto && self.date < today
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Liability {
    CreditCard(CreditCard),
    /// 房租、社保、物业费这类按固定周期缴纳的款项。存储里的标签仍是 `recurring`。
    #[serde(rename = "rent")]
    Recurring(Recurring),
    Loan(Loan),
}

impl Liability {
    pub fn name(&self) -> &str {
        match self {
            Self::CreditCard(card) => &card.name,
            Self::Recurring(recurring) => &recurring.name,
            Self::Loan(loan) => &loan.name,
        }
    }

    pub fn currency(&self) -> Fiat {
        match self {
            Self::CreditCard(card) => card.currency,
            Self::Recurring(recurring) => recurring.currency,
            Self::Loan(loan) => loan.currency,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::CreditCard(card) => card.validate(),
            Self::Recurring(recurring) => recurring.validate(),
            Self::Loan(loan) => loan.validate(),
        }
    }

    /// 计入负债总额的金额：信用卡待还、贷款剩余本金；定期缴费不算。
    pub fn owed(&self, today: NaiveDate) -> Decimal {
        match self {
            Self::CreditCard(card) => card.state(today).owed,
            Self::Recurring(_) => Decimal::ZERO,
            Self::Loan(loan) => loan.remaining_principal(today),
        }
    }

    /// 最近的几次还款事项：上一次（供历史）和下一次，信用卡另含所有未还的账单。
    pub fn dues(&self, today: NaiveDate) -> Vec<Due> {
        match self {
            Self::CreditCard(card) => card.dues(today),
            Self::Recurring(recurring) => recurring.dues(today),
            Self::Loan(loan) => loan.dues(today),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn card(statement_day: u32, due: DueRule) -> CreditCard {
        CreditCard {
            name: "招行 经典白".into(),
            last4: Some("8812".into()),
            currency: Fiat::Cny,
            limit: dec("50000"),
            statement_day,
            due,
            auto_pay: false,
            bills: Vec::new(),
            note: None,
        }
    }

    fn loan(principal: &str, method: Repayment) -> Loan {
        Loan {
            name: "浦东房贷".into(),
            kind: LoanKind::Mortgage,
            group: None,
            currency: Fiat::Cny,
            principal: dec(principal),
            annual_rate: dec("3.10"),
            months: 360,
            method,
            first_payment: day("2027-01-20"),
            note: None,
        }
    }

    #[test]
    fn extreme_loans_stay_within_decimal_range() {
        rust_i18n::set_locale("zh-CN");
        // 合法范围内最极端的一笔：一万亿本金、年利率 100%、600 期。
        let mut extreme = loan("1000000000000", Repayment::EqualInstallment);
        extreme.annual_rate = dec("100");
        extreme.months = 600;
        assert!(extreme.validate().is_ok());
        let schedule = extreme.schedule();
        assert_eq!(schedule.len(), 600);
        assert!(extreme.total_interest() > Decimal::ZERO);
        let mut too_big = loan("1000000000001", Repayment::EqualPrincipal);
        too_big.months = 12;
        assert!(
            too_big
                .validate()
                .unwrap_err()
                .contains("本金超出可记录范围")
        );
    }

    #[test]
    fn due_rules() {
        let fixed = card(12, DueRule::FixedDay(8));
        // 账单日 12 号、还款日每月 8 号：下个月的 8 号。
        assert_eq!(fixed.due_of(day("2026-11-12")), day("2026-12-08"));
        // 还款日大于账单日：同月。
        let same_month = card(5, DueRule::FixedDay(25));
        assert_eq!(same_month.due_of(day("2026-11-05")), day("2026-11-25"));
        let after = card(12, DueRule::AfterStatement(20));
        assert_eq!(after.due_of(day("2026-11-12")), day("2026-12-02"));
    }

    #[test]
    fn statement_day_31_clamps_in_short_months() {
        let end_of_month = card(31, DueRule::AfterStatement(20));
        assert_eq!(
            end_of_month.latest_statement(day("2027-03-05")),
            day("2027-02-28")
        );
        assert_eq!(
            end_of_month.next_statement(day("2027-03-05")),
            day("2027-03-31")
        );
        assert_eq!(
            end_of_month.latest_statement(day("2027-04-30")),
            day("2027-04-30")
        );
    }

    #[test]
    fn card_states_follow_the_bills() {
        let mut card = card(12, DueRule::FixedDay(8));
        // 12-05：还没到本月账单日。
        assert_eq!(card.state(day("2026-12-05")).status, CardStatus::NotBilled);
        // 12-13：已过账单日但没填账单。
        let state = card.state(day("2026-12-13"));
        assert_eq!(state.status, CardStatus::NeedsBill);
        assert_eq!(state.due, day("2027-01-08"));
        // 填了账单：待还。
        card.set_bill(day("2026-12-12"), dec("6320"), None);
        let state = card.state(day("2026-12-13"));
        assert_eq!((state.status, state.owed), (CardStatus::Due, dec("6320")));
        assert_eq!(card.utilisation(day("2026-12-13")), dec("0.1264"));
        // 还款日当天仍是待还，次日逾期。
        assert_eq!(card.state(day("2027-01-08")).status, CardStatus::Due);
        assert_eq!(card.state(day("2027-01-09")).status, CardStatus::Overdue);
        // 标记已还。
        assert!(card.mark_paid(day("2027-01-02")));
        assert_eq!(card.state(day("2027-01-02")).status, CardStatus::Paid);
        assert_eq!(card.state(day("2027-01-02")).owed, Decimal::ZERO);
        assert!(!card.mark_paid(day("2027-01-02")));
        // 下个账单日前，已还保持；账单日后又要填新账单。
        assert_eq!(card.state(day("2027-01-11")).status, CardStatus::Paid);
        assert_eq!(card.state(day("2027-01-13")).status, CardStatus::NeedsBill);
    }

    #[test]
    fn a_card_can_be_marked_paid_without_filling_in_the_bill() {
        let mut card = card(16, DueRule::FixedDay(4));
        // 11-16 出账、12-04 该还，账单没填，12-06 已逾期。
        let today = day("2026-12-06");
        let overdue = card
            .dues(today)
            .into_iter()
            .find(|due| due.date == day("2026-12-04"))
            .unwrap();
        assert!(overdue.overdue(today) && overdue.markable);
        // 12-16 才出账的下一期还不能标记。
        let next = card
            .dues(today)
            .into_iter()
            .find(|due| due.date == day("2027-01-04"))
            .unwrap();
        assert!(!next.markable);
        assert!(!card.settle_due(day("2027-01-04"), today));

        assert_eq!(card.payable_statement(today), Some(day("2026-11-16")));
        assert!(card.settle_due(day("2026-12-04"), today));
        let bill = card.bill_for(day("2026-11-16")).unwrap();
        assert_eq!(
            (bill.amount, bill.paid.as_ref().unwrap().amount),
            (None, None)
        );
        assert!(card.dues(today).iter().all(|due| !due.overdue(today)));
        assert_eq!(card.state(today).status, CardStatus::Paid);
        assert_eq!(card.payable_statement(today), None);
        assert!(!card.mark_paid(today));

        // 之后补填这期金额，已还的记录也带上金额。
        card.set_bill(day("2026-11-16"), dec("820"), None);
        let bill = card.bill_for(day("2026-11-16")).unwrap();
        assert_eq!(bill.paid.as_ref().unwrap().amount, Some(dec("820")));
        assert_eq!(card.state(today).owed, Decimal::ZERO);
    }

    #[test]
    fn an_auto_pay_card_without_a_bill_has_nothing_to_mark() {
        let mut card = card(16, DueRule::FixedDay(4));
        card.auto_pay = true;
        let today = day("2026-12-06");
        assert_eq!(card.payable_statement(today), None);
        assert!(card.dues(today).iter().all(|due| !due.markable));
    }

    #[test]
    fn bills_saved_before_amounts_became_optional_still_load() {
        let old = r#"{"statement":"2026-11-12","amount":"6320","minimum":null,"paid":{"date":"2026-12-01","amount":"6320"}}"#;
        let bill: Bill = serde_json::from_str(old).unwrap();
        assert_eq!(bill.amount, Some(dec("6320")));
        assert_eq!(bill.paid.unwrap().amount, Some(dec("6320")));
    }

    #[test]
    fn auto_pay_settles_on_the_due_date() {
        let mut card = card(12, DueRule::FixedDay(8));
        card.auto_pay = true;
        card.set_bill(day("2026-12-12"), dec("100"), None);
        assert_eq!(card.state(day("2027-01-07")).status, CardStatus::Due);
        assert_eq!(card.state(day("2027-01-08")).owed, Decimal::ZERO);
        assert_ne!(card.state(day("2027-01-09")).status, CardStatus::Overdue);
    }

    #[test]
    fn swipe_deadline_switches_after_the_statement_day() {
        let card = card(12, DueRule::FixedDay(8));
        // 账单日当天及之前刷：记入本期，次月 8 日还。
        assert_eq!(card.swipe_deadline(day("2026-12-05")), day("2027-01-08"));
        assert_eq!(card.grace_days(day("2026-12-05")), 34);
        assert_eq!(card.swipe_deadline(day("2026-12-12")), day("2027-01-08"));
        // 账单日后刷：记入下期，再下一个月还。
        assert_eq!(card.swipe_deadline(day("2026-12-13")), day("2027-02-08"));
        assert_eq!(card.grace_days(day("2026-12-13")), 57);
    }

    /// 改名前存下的房租仍能读出，写回去也还是原来的格式。
    #[test]
    fn stored_rent_reads_as_a_recurring_payment() {
        let stored = r#"{"kind":"rent","name":"Flat","currency":"CNY","amount":"3000","cycle":"monthly","pay_day":5,"lease_start":"2026-01-05","lease_end":"2026-12-31","auto_pay":false}"#;
        let liability: Liability = serde_json::from_str(stored).unwrap();
        let Liability::Recurring(payment) = &liability else {
            panic!("expected a recurring payment");
        };
        assert_eq!(payment.start, day("2026-01-05"));
        assert_eq!(payment.end, Some(day("2026-12-31")));
        let written = serde_json::to_value(&liability).unwrap();
        assert_eq!(written["kind"], "rent");
        assert_eq!(written["lease_start"], "2026-01-05");
        assert_eq!(written["lease_end"], "2026-12-31");
    }

    #[test]
    fn recurring_payment_dates_and_paid_flags() {
        let mut recurring = Recurring {
            name: "浦东 2 室".into(),
            currency: Fiat::Cny,
            amount: dec("15600"),
            cycle: PaymentCycle::Quarterly,
            pay_day: 3,
            start: day("2026-09-01"),
            end: Some(day("2027-06-30")),
            deposit: Some(dec("5200")),
            auto_pay: false,
            payments: Vec::new(),
            note: None,
        };
        assert_eq!(recurring.pay_date(0), day("2026-09-03"));
        assert_eq!(recurring.pay_date(1), day("2026-12-03"));
        assert_eq!(
            recurring.next_payment(day("2026-12-05")),
            Some(day("2027-03-03"))
        );
        assert_eq!(
            recurring.next_payment(day("2027-03-03")),
            Some(day("2027-03-03"))
        );
        // 租约到 2027-06-30：6-03 之后没有下一期了。
        assert_eq!(recurring.next_payment(day("2027-06-04")), None);
        assert_eq!(recurring.per_month(), dec("5200"));

        // 12-05：12-03 那期没付，算逾期。
        assert_eq!(recurring.overdue_period(day("2026-12-05")), Some(1));
        recurring.mark_paid(1, day("2026-12-05"));
        assert_eq!(recurring.overdue_period(day("2026-12-05")), None);
        assert!(recurring.is_paid(1, day("2026-12-05")));
        assert!(!recurring.is_paid(2, day("2026-12-05")));
        // 自动扣款：到了付款日就算已付。
        recurring.auto_pay = true;
        assert!(recurring.is_paid(2, day("2027-03-03")));
        assert!(!recurring.is_paid(2, day("2027-03-02")));
    }

    #[test]
    fn mortgage_check_values() {
        let one_million = loan("1000000", Repayment::EqualInstallment);
        assert_eq!(one_million.first_payment_amount(), dec("4270.16"));
        assert_eq!(one_million.total_interest(), dec("537259.04"));
        let two_million = loan("2000000", Repayment::EqualInstallment);
        assert_eq!(two_million.first_payment_amount(), dec("8540.33"));
        assert_eq!(two_million.total_interest(), dec("1074518.07"));
    }

    #[test]
    fn schedules_pay_off_exactly() {
        for method in Repayment::ALL {
            let loan = loan("1000000", method);
            let rows = loan.schedule();
            assert_eq!(rows.len(), 360);
            assert_eq!(
                rows.iter().map(|row| row.principal).sum::<Decimal>(),
                loan.principal
            );
            assert_eq!(rows.last().unwrap().balance, Decimal::ZERO);
            for row in &rows {
                assert_eq!(row.payment, row.principal + row.interest);
            }
            // 逐期取整的利息合计与理论总利息只差几块钱。
            let interest: Decimal = rows.iter().map(|row| row.interest).sum();
            assert!(
                (interest - loan.total_interest()).abs() < dec("5"),
                "{method:?}"
            );
        }
    }

    #[test]
    fn equal_principal_first_and_last_rows() {
        let loan = loan("360000", Repayment::EqualPrincipal);
        let rows = loan.schedule();
        // 每期本金 1000，首期利息 360000 × 3.10% / 12 = 930。
        assert_eq!(rows[0].principal, dec("1000"));
        assert_eq!(rows[0].interest, dec("930"));
        assert_eq!(rows[0].payment, dec("1930"));
        let last = rows.last().unwrap();
        assert_eq!(last.principal, dec("1000"));
        assert_eq!(last.interest, dec("2.58"));
    }

    #[test]
    fn zero_rate_splits_the_principal_evenly() {
        let mut free = loan("12000", Repayment::EqualInstallment);
        free.annual_rate = Decimal::ZERO;
        free.months = 12;
        assert_eq!(free.first_payment_amount(), dec("1000"));
        assert_eq!(free.total_interest(), Decimal::ZERO);
    }

    #[test]
    fn paid_periods_follow_today() {
        let loan = loan("1000000", Repayment::EqualInstallment);
        assert_eq!(loan.paid_periods(day("2027-01-19")), 0);
        assert_eq!(loan.remaining_principal(day("2027-01-19")), dec("1000000"));
        assert_eq!(loan.paid_periods(day("2027-01-20")), 1);
        assert_eq!(loan.paid_periods(day("2029-12-20")), 36);
        assert!(loan.remaining_principal(day("2029-12-20")) < dec("1000000"));
        assert_eq!(loan.paid_periods(day("2060-01-01")), 360);
        assert_eq!(loan.remaining_principal(day("2060-01-01")), Decimal::ZERO);
        assert_eq!(loan.maturity(), day("2056-12-20"));
        // 31 日起付的贷款，小月取月末。
        let mut late = loan.clone();
        late.first_payment = day("2027-01-31");
        assert_eq!(late.payment_date(2), day("2027-02-28"));
        assert_eq!(late.payment_date(3), day("2027-03-31"));
    }

    #[test]
    fn dues_list_the_latest_and_the_next_event() {
        let loan = Liability::Loan(loan("1000000", Repayment::EqualInstallment));
        let dues = loan.dues(day("2027-02-10"));
        assert_eq!(dues.len(), 2);
        assert!(dues[0].settled && dues[0].date == day("2027-01-20"));
        assert!(!dues[1].settled && dues[1].date == day("2027-02-20"));
        // 还款日当天月供还没算作已处理。
        assert!(!loan.dues(day("2027-02-20")).last().unwrap().settled);

        let mut owed_card = card(12, DueRule::FixedDay(8));
        owed_card.set_bill(day("2026-12-12"), dec("6320"), None);
        let card = Liability::CreditCard(owed_card);
        let dues = card.dues(day("2027-01-09"));
        let overdue: Vec<_> = dues
            .iter()
            .filter(|due| due.overdue(day("2027-01-09")))
            .collect();
        assert_eq!(overdue.len(), 1);
        assert_eq!(overdue[0].amount, Some(dec("6320")));
        assert_eq!(card.owed(day("2027-01-09")), dec("6320"));
    }

    #[test]
    fn serialization_tags_each_kind() {
        let value =
            serde_json::to_value(Liability::Loan(loan("1000", Repayment::EqualInstallment)))
                .unwrap();
        assert_eq!(value["kind"], "loan");
        assert_eq!(value["type"], "mortgage");
        let round: Liability = serde_json::from_value(value).unwrap();
        assert_eq!(round.name(), "浦东房贷");
    }
}
