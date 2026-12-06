//! 订阅：平台、月付或年付、是否自动续费。

use chrono::{Datelike, Duration, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::add_months;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cycle {
    Monthly,
    Yearly,
}

impl Cycle {
    pub const ALL: [Cycle; 2] = [Self::Monthly, Self::Yearly];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Monthly => t!("cycle.monthly"),
            Self::Yearly => t!("cycle.yearly"),
        }
    }

    fn months(self) -> i32 {
        match self {
            Self::Monthly => 1,
            Self::Yearly => 12,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    AppStore,
    GooglePlay,
    Web,
    Steam,
    WeChat,
    Alipay,
    Other(String),
}

impl Platform {
    pub const PRESETS: [Platform; 6] = [
        Self::AppStore,
        Self::GooglePlay,
        Self::Web,
        Self::Steam,
        Self::WeChat,
        Self::Alipay,
    ];

    pub fn label(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::AppStore => "App Store".into(),
            Self::GooglePlay => "Google Play".into(),
            Self::Web => t!("platform.web"),
            Self::Steam => "Steam".into(),
            Self::WeChat => t!("platform.wechat"),
            Self::Alipay => t!("platform.alipay"),
            Self::Other(name) => name.as_str().into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub name: String,
    pub platform: Platform,
    /// 每期金额。
    pub amount: Decimal,
    pub currency: Fiat,
    pub cycle: Cycle,
    /// 首次扣费日，也是续费日的锚点。
    pub first_charge: NaiveDate,
    pub auto_renew: bool,
    /// 关闭续费后的到期日，或手动结束日。
    #[serde(default)]
    pub ended: Option<NaiveDate>,
    /// 扣款信用卡：负债里信用卡的 id。
    #[serde(default)]
    pub payment: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
}

/// 订阅此刻的状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 自动续费中。
    Renewing,
    /// 已关闭续费，到期日前仍有效。
    Ending(NaiveDate),
    /// 已结束。
    Ended,
}

impl Subscription {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("subscription.name_required").into_owned());
        }
        crate::within_limit(self.amount, &t!("field.period_amount"))?;
        if self.amount <= Decimal::ZERO {
            return Err(t!("liability.amount_positive").into_owned());
        }
        if let Platform::Other(name) = &self.platform
            && name.trim().is_empty()
        {
            return Err(t!("subscription.platform_required").into_owned());
        }
        if let Some(ended) = self.ended
            && ended < self.first_charge
        {
            return Err(t!("subscription.end_before_start").into_owned());
        }
        if !self.auto_renew && self.ended.is_none() {
            return Err(t!("subscription.end_required").into_owned());
        }
        Ok(())
    }

    /// 第 `index` 次扣费日（从 0 起）。月付锚定首扣的「日」，小月取月末。
    pub fn charge_date(&self, index: i32) -> NaiveDate {
        let start = self.first_charge;
        add_months(start, self.cycle.months() * index, start.day())
    }

    pub fn state(&self, today: NaiveDate) -> State {
        if self.auto_renew && self.ended.is_none() {
            State::Renewing
        } else {
            match self.ended {
                Some(ended) if today <= ended => State::Ending(ended),
                _ => State::Ended,
            }
        }
    }

    /// 有效：自动续费中，或还在「到期为止」的期内。
    pub fn is_effective(&self, today: NaiveDate) -> bool {
        !matches!(self.state(today), State::Ended)
    }

    /// 自动续费时，从 `today` 起（含）的下一次扣费日。
    pub fn next_charge(&self, today: NaiveDate) -> Option<NaiveDate> {
        if !matches!(self.state(today), State::Renewing) {
            return None;
        }
        (0..)
            .map(|index| self.charge_date(index))
            .take(5_000)
            .find(|date| *date >= today)
    }

    /// 包含 `today` 的这一期的最后一天；还没开始扣费时是第一期的最后一天。
    pub fn period_end(&self, today: NaiveDate) -> NaiveDate {
        let index = (0..)
            .take(5_000)
            .find(|index| self.charge_date(*index + 1) > today)
            .unwrap_or(0);
        self.charge_date(index + 1) - Duration::days(1)
    }

    /// 关闭续费：到期日取当前这一期的最后一天。
    pub fn close_renewal(&mut self, today: NaiveDate) {
        self.ended = Some(self.period_end(today));
        self.auto_renew = false;
    }

    /// 重新开启续费，锚点不变。
    pub fn reopen(&mut self) {
        self.auto_renew = true;
        self.ended = None;
    }

    /// 立即结束，例如已退款。
    pub fn end_on(&mut self, date: NaiveDate) {
        self.ended = Some(date);
        self.auto_renew = false;
    }

    /// 从首扣到 `min(today, 到期日)` 已发生的扣费次数。
    pub fn paid_count(&self, today: NaiveDate) -> u32 {
        let until = self.ended.map_or(today, |ended| ended.min(today));
        (0..)
            .map(|index| self.charge_date(index))
            .take_while(|date| *date <= until)
            .take(5_000)
            .count() as u32
    }

    pub fn paid_total(&self, today: NaiveDate) -> Decimal {
        self.amount * Decimal::from(self.paid_count(today))
    }

    /// 月均：月付是金额，年付是金额 ÷ 12。
    pub fn per_month(&self) -> Decimal {
        match self.cycle {
            Cycle::Monthly => self.amount,
            Cycle::Yearly => self.amount / Decimal::from(12),
        }
    }

    pub fn per_year(&self) -> Decimal {
        self.per_month() * Decimal::from(12)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn sub(first: &str, cycle: Cycle) -> Subscription {
        Subscription {
            name: "iCloud+".into(),
            platform: Platform::AppStore,
            amount: "21".parse().unwrap(),
            currency: Fiat::Cny,
            cycle,
            first_charge: day(first),
            auto_renew: true,
            ended: None,
            payment: None,
            note: None,
        }
    }

    #[test]
    fn month_end_anchor_survives_short_months() {
        let monthly = sub("2027-01-31", Cycle::Monthly);
        assert_eq!(
            monthly.next_charge(day("2027-02-01")),
            Some(day("2027-02-28"))
        );
        assert_eq!(
            monthly.next_charge(day("2027-03-01")),
            Some(day("2027-03-31"))
        );
        let leap = sub("2028-01-31", Cycle::Monthly);
        assert_eq!(leap.next_charge(day("2028-02-01")), Some(day("2028-02-29")));
        // 今天正好是扣费日，仍算下一次。
        assert_eq!(
            monthly.next_charge(day("2027-03-31")),
            Some(day("2027-03-31"))
        );
    }

    #[test]
    fn yearly_leap_day_clamps() {
        let yearly = sub("2028-02-29", Cycle::Yearly);
        assert_eq!(
            yearly.next_charge(day("2028-03-01")),
            Some(day("2029-02-28"))
        );
        assert_eq!(
            yearly.next_charge(day("2029-03-01")),
            Some(day("2030-02-28"))
        );
    }

    #[test]
    fn closing_renewal_ends_the_current_period() {
        let mut monthly = sub("2027-01-08", Cycle::Monthly);
        monthly.close_renewal(day("2027-03-20"));
        assert!(!monthly.auto_renew);
        assert_eq!(monthly.ended, Some(day("2027-04-07")));
        assert_eq!(
            monthly.state(day("2027-04-07")),
            State::Ending(day("2027-04-07"))
        );
        assert_eq!(monthly.state(day("2027-04-08")), State::Ended);
        assert_eq!(monthly.next_charge(day("2027-03-20")), None);
        // 到期日前仍计入有效，之后不再计。
        assert!(monthly.is_effective(day("2027-04-07")));
        assert!(!monthly.is_effective(day("2027-04-08")));
        // 到期后最后一次扣费是 4-07 之前的 3-08，共 3 次。
        assert_eq!(monthly.paid_count(day("2028-01-01")), 3);

        monthly.reopen();
        assert_eq!(monthly.state(day("2027-05-01")), State::Renewing);
        assert_eq!(
            monthly.next_charge(day("2027-05-01")),
            Some(day("2027-05-08"))
        );
    }

    #[test]
    fn closing_on_the_charge_day_covers_the_period_that_just_started() {
        let mut yearly = sub("2026-12-31", Cycle::Yearly);
        yearly.close_renewal(day("2027-12-31"));
        assert_eq!(yearly.ended, Some(day("2028-12-30")));
    }

    #[test]
    fn ending_early_stops_charges() {
        let mut monthly = sub("2027-01-08", Cycle::Monthly);
        monthly.end_on(day("2027-02-20"));
        assert_eq!(monthly.state(day("2027-02-21")), State::Ended);
        assert_eq!(monthly.paid_count(day("2027-06-01")), 2);
        assert_eq!(monthly.paid_total(day("2027-06-01")), "42".parse().unwrap());
    }

    #[test]
    fn monthly_and_yearly_totals() {
        let yearly = Subscription {
            amount: "120".parse().unwrap(),
            ..sub("2027-01-01", Cycle::Yearly)
        };
        assert_eq!(yearly.per_month(), "10".parse().unwrap());
        assert_eq!(yearly.per_year(), "120".parse().unwrap());
        assert_eq!(
            sub("2027-01-01", Cycle::Monthly).per_year(),
            "252".parse().unwrap()
        );
    }

    #[test]
    fn validation_requires_an_end_without_renewal() {
        let mut bad = sub("2027-01-01", Cycle::Monthly);
        bad.auto_renew = false;
        assert!(bad.validate().is_err());
        bad.ended = Some(day("2027-01-31"));
        assert!(bad.validate().is_ok());
        bad.ended = Some(day("2026-12-31"));
        assert!(bad.validate().is_err());
    }
}
