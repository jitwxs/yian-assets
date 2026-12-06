//! 攒钱计划：在起止日期内的目标，期初和当前金额取自账本快照。

use chrono::NaiveDate;
use ledger::Fiat;
use rust_decimal::Decimal;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::days_per_month;

/// 目标类型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// 期间净增加这么多。
    Increase(Decimal),
    /// 结束时余额达到这么多。
    Reach(Decimal),
}

impl Goal {
    pub fn amount(&self) -> Decimal {
        match self {
            Self::Increase(amount) | Self::Reach(amount) => *amount,
        }
    }
}

/// 统计范围。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    NetWorth,
    /// 选定账户的名字。
    Accounts(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    /// 期初、当前、目标都按它估值。
    pub currency: Fiat,
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub goal: Goal,
    pub scope: Scope,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotStarted,
    Active,
    Achieved,
    Missed,
}

/// 计划的进展。
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub status: Status,
    /// 期初取自哪一期，以及这一期是不是在起始日之后。
    pub start_date: NaiveDate,
    pub start_after: bool,
    pub start_value: Decimal,
    /// 当前取自哪一期。
    pub current_date: NaiveDate,
    pub current_value: Decimal,
    pub goal_value: Decimal,
    /// 需攒、已攒（可为负）。
    pub needed: Decimal,
    pub saved: Decimal,
    /// 0 到 1。
    pub fraction: Decimal,
    /// 相对计划线：正为领先，负为落后。
    pub gap: Decimal,
    pub per_month: Decimal,
}

impl Plan {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("plan.name_required").into_owned());
        }
        if self.end <= self.start {
            return Err(t!("plan.end_after_start").into_owned());
        }
        crate::within_limit(self.goal.amount(), &t!("field.goal"))?;
        if self.goal.amount() <= Decimal::ZERO {
            return Err(t!("plan.goal_positive").into_owned());
        }
        if let Scope::Accounts(accounts) = &self.scope
            && accounts.is_empty()
        {
            return Err(t!("plan.account_required").into_owned());
        }
        Ok(())
    }

    /// 期初快照：起始日当天或之前最近一期；没有则之后最近一期。返回 `(下标, 是否在起始日之后)`。
    pub fn start_index(&self, series: &[(NaiveDate, Decimal)]) -> Option<(usize, bool)> {
        match series.iter().rposition(|(date, _)| *date <= self.start) {
            Some(index) => Some((index, false)),
            None => (!series.is_empty()).then_some((0, true)),
        }
    }

    /// 计划线在 `date` 应到的值。
    pub fn expected(&self, start_value: Decimal, needed: Decimal, date: NaiveDate) -> Decimal {
        let total = (self.end - self.start).num_days().max(1);
        let elapsed = (date - self.start).num_days().clamp(0, total);
        start_value + needed * Decimal::from(elapsed) / Decimal::from(total)
    }

    /// `series` 按日期升序。没有任何一期时返回 `None`（缺数据）。
    pub fn progress(&self, series: &[(NaiveDate, Decimal)], today: NaiveDate) -> Option<Progress> {
        let (start_index, start_after) = self.start_index(series)?;
        let (start_date, start_value) = series[start_index];
        let horizon = today.min(self.end);
        let current_index = series
            .iter()
            .rposition(|(date, _)| *date <= horizon)
            .filter(|index| *index >= start_index)
            .unwrap_or(start_index);
        let (current_date, current_value) = series[current_index];

        let goal_value = match &self.goal {
            Goal::Increase(amount) => start_value + amount,
            Goal::Reach(amount) => *amount,
        };
        let needed = goal_value - start_value;
        let saved = current_value - start_value;
        let fraction = if needed <= Decimal::ZERO {
            Decimal::ONE
        } else {
            (saved / needed).clamp(Decimal::ZERO, Decimal::ONE)
        };
        let gap = current_value - self.expected(start_value, needed, current_date);
        let months_left = (Decimal::from((self.end - today).num_days().max(0)) / days_per_month())
            .max(Decimal::ONE);
        let per_month = (goal_value - current_value).max(Decimal::ZERO) / months_left;
        let status = if today < self.start {
            Status::NotStarted
        } else if current_value >= goal_value {
            Status::Achieved
        } else if today > self.end {
            Status::Missed
        } else {
            Status::Active
        };
        Some(Progress {
            status,
            start_date,
            start_after,
            start_value,
            current_date,
            current_value,
            goal_value,
            needed,
            saved,
            fraction,
            gap,
            per_month,
        })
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

    fn plan(goal: Goal) -> Plan {
        Plan {
            name: "买车首付".into(),
            currency: Fiat::Cny,
            start: day("2027-01-01"),
            end: day("2027-12-31"),
            goal,
            scope: Scope::NetWorth,
            note: None,
        }
    }

    fn series() -> Vec<(NaiveDate, Decimal)> {
        vec![
            (day("2026-11-30"), dec("200000")),
            (day("2026-12-31"), dec("210000")),
            (day("2027-04-30"), dec("272000")),
        ]
    }

    #[test]
    fn increase_goal_uses_the_snapshot_before_the_start() {
        let progress = plan(Goal::Increase(dec("100000")))
            .progress(&series(), day("2027-05-05"))
            .unwrap();
        assert_eq!(progress.start_date, day("2026-12-31"));
        assert!(!progress.start_after);
        assert_eq!(progress.current_date, day("2027-04-30"));
        assert_eq!(progress.goal_value, dec("310000"));
        assert_eq!(progress.needed, dec("100000"));
        assert_eq!(progress.saved, dec("62000"));
        assert_eq!(progress.fraction, dec("0.62"));
        assert_eq!(progress.status, Status::Active);
        // 计划线：到 4-30 应到 210000 + 100000 × 119 / 364。
        assert_eq!(progress.gap.round_dp(2), dec("29307.69"));
        // 距结束 240 天，约 7.88 个月。
        assert_eq!(progress.per_month.round_dp(0), dec("4819"));
    }

    #[test]
    fn reach_goal_ignores_the_starting_value() {
        let progress = plan(Goal::Reach(dec("300000")))
            .progress(&series(), day("2027-05-05"))
            .unwrap();
        assert_eq!(progress.goal_value, dec("300000"));
        assert_eq!(progress.needed, dec("90000"));
        assert_eq!(progress.fraction.round_dp(3), dec("0.689"));
    }

    #[test]
    fn falls_back_to_the_next_snapshot_when_nothing_precedes_the_start() {
        let series = vec![
            (day("2027-01-31"), dec("500")),
            (day("2027-02-28"), dec("600")),
        ];
        let progress = plan(Goal::Increase(dec("1000")))
            .progress(&series, day("2027-03-15"))
            .unwrap();
        assert_eq!(progress.start_date, day("2027-01-31"));
        assert!(progress.start_after);
        assert_eq!(progress.saved, dec("100"));
    }

    #[test]
    fn no_snapshots_means_no_progress() {
        assert_eq!(
            plan(Goal::Increase(dec("1"))).progress(&[], day("2027-05-05")),
            None
        );
    }

    #[test]
    fn statuses_follow_the_dates_and_the_value() {
        let goal = Goal::Increase(dec("50000"));
        let not_started = plan(goal.clone())
            .progress(&series(), day("2026-12-20"))
            .unwrap();
        assert_eq!(not_started.status, Status::NotStarted);
        // 当前值取不到起始日之后的快照，进展为 0。
        assert_eq!(not_started.saved, Decimal::ZERO);

        let achieved = plan(goal.clone())
            .progress(&series(), day("2027-05-05"))
            .unwrap();
        assert_eq!(achieved.status, Status::Achieved);
        assert_eq!(achieved.per_month, Decimal::ZERO);

        let missed = plan(Goal::Increase(dec("100000")))
            .progress(&series(), day("2028-02-01"))
            .unwrap();
        assert_eq!(missed.status, Status::Missed);
    }

    #[test]
    fn a_goal_already_met_at_the_start_counts_as_full() {
        let progress = plan(Goal::Reach(dec("150000")))
            .progress(&series(), day("2027-05-05"))
            .unwrap();
        assert!(progress.needed <= Decimal::ZERO);
        assert_eq!(progress.fraction, Decimal::ONE);
        assert_eq!(progress.status, Status::Achieved);
    }

    #[test]
    fn validation_catches_bad_input() {
        let mut bad = plan(Goal::Increase(dec("1")));
        bad.end = bad.start;
        assert!(bad.validate().is_err());
        assert!(plan(Goal::Increase(Decimal::ZERO)).validate().is_err());
        let mut empty = plan(Goal::Increase(dec("1")));
        empty.scope = Scope::Accounts(Vec::new());
        assert!(empty.validate().is_err());
    }
}
