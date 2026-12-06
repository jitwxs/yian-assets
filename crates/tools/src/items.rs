//! 物品：购买记录、日均成本、复购的平均单价和补货周期。

use chrono::{Duration, NaiveDate};
use ledger::Fiat;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use rust_i18n::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Purchase {
    pub date: NaiveDate,
    /// 这一次的总价。
    pub price: Decimal,
    pub currency: Fiat,
    pub quantity: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    InUse,
    Idle,
    Sold {
        date: NaiveDate,
        price: Decimal,
        currency: Fiat,
    },
    /// 用完或丢弃。
    Used {
        date: NaiveDate,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    /// 至少一条，按添加顺序。
    pub purchases: Vec<Purchase>,
    pub status: Status,
    #[serde(default)]
    pub warranty_until: Option<NaiveDate>,
    #[serde(default)]
    pub note: Option<String>,
}

/// 折成同一币种后的成本。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub spent: Decimal,
    pub recovered: Decimal,
    pub net: Decimal,
    pub days: i64,
    pub per_day: Decimal,
}

/// 复购指标，至少买过两次才有。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repurchase {
    pub count: usize,
    /// 平均单价 = 总价 ÷ 总数量。
    pub unit_price: Decimal,
    /// 平均补货周期（天）。
    pub interval_days: Decimal,
    pub next: NaiveDate,
    pub per_year: Decimal,
}

impl Item {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("item.name_required").into_owned());
        }
        if self.purchases.is_empty() {
            return Err(t!("item.purchase_required").into_owned());
        }
        for purchase in &self.purchases {
            crate::within_limit(purchase.price, &t!("field.price"))?;
            crate::within_limit(purchase.quantity, &t!("field.quantity"))?;
            if purchase.price < Decimal::ZERO {
                return Err(t!("item.price_negative").into_owned());
            }
            if purchase.quantity <= Decimal::ZERO {
                return Err(t!("item.quantity_positive").into_owned());
            }
        }
        let first = self.first_purchase();
        match &self.status {
            Status::Sold { date, price, .. } => {
                crate::within_limit(*price, &t!("field.sale_price"))?;
                if *price < Decimal::ZERO {
                    return Err(t!("item.sale_price_negative").into_owned());
                }
                if *date < first {
                    return Err(t!("item.sold_before_bought").into_owned());
                }
            }
            Status::Used { date } if *date < first => {
                return Err(t!("item.ended_before_bought").into_owned());
            }
            _ => {}
        }
        Ok(())
    }

    pub fn first_purchase(&self) -> NaiveDate {
        self.purchases
            .iter()
            .map(|purchase| purchase.date)
            .min()
            .expect("an item has a purchase")
    }

    pub fn last_purchase(&self) -> &Purchase {
        self.purchases
            .iter()
            .max_by_key(|purchase| purchase.date)
            .expect("an item has a purchase")
    }

    /// 在手：使用中或闲置。
    pub fn in_hand(&self) -> bool {
        matches!(self.status, Status::InUse | Status::Idle)
    }

    /// 结束日：卖出或用完的日期。
    pub fn ended(&self) -> Option<NaiveDate> {
        match &self.status {
            Status::Sold { date, .. } | Status::Used { date } => Some(*date),
            _ => None,
        }
    }

    pub fn days_used(&self, today: NaiveDate) -> i64 {
        let end = self.ended().unwrap_or(today);
        ((end - self.first_purchase()).num_days() + 1).max(1)
    }

    /// 折成 `convert` 给出的币种。任何一笔缺汇率时返回 `None`。
    pub fn cost(
        &self,
        today: NaiveDate,
        convert: impl Fn(Decimal, Fiat) -> Option<Decimal>,
    ) -> Option<Cost> {
        let mut spent = Decimal::ZERO;
        for purchase in &self.purchases {
            spent += convert(purchase.price, purchase.currency)?;
        }
        let recovered = match &self.status {
            Status::Sold {
                price, currency, ..
            } => convert(*price, *currency)?,
            _ => Decimal::ZERO,
        };
        let net = spent - recovered;
        let days = self.days_used(today);
        Some(Cost {
            spent,
            recovered,
            net,
            days,
            per_day: net / Decimal::from(days),
        })
    }

    /// 复购指标。买过不到两次，或缺汇率时没有。
    pub fn repurchase(
        &self,
        today: NaiveDate,
        convert: impl Fn(Decimal, Fiat) -> Option<Decimal>,
    ) -> Option<Repurchase> {
        let count = self.purchases.len();
        if count < 2 {
            return None;
        }
        let mut total = Decimal::ZERO;
        let mut quantity = Decimal::ZERO;
        for purchase in &self.purchases {
            total += convert(purchase.price, purchase.currency)?;
            quantity += purchase.quantity;
        }
        let first = self.first_purchase();
        let last = self.last_purchase().date;
        let interval_days = Decimal::from((last - first).num_days()) / Decimal::from(count - 1);
        let next = last + Duration::days(interval_days.round().to_i64().unwrap_or(0));
        let years =
            (Decimal::from((today - first).num_days()) / Decimal::new(36525, 2)).max(Decimal::ONE);
        Some(Repurchase {
            count,
            unit_price: total / quantity,
            interval_days,
            next,
            per_year: total / years,
        })
    }

    /// 保修在 `within` 天内到期（含当天）。
    pub fn warranty_soon(&self, today: NaiveDate, within: i64) -> bool {
        self.warranty_until
            .is_some_and(|until| until >= today && (until - today).num_days() <= within)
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

    fn purchase(date: &str, price: &str, currency: Fiat, quantity: &str) -> Purchase {
        Purchase {
            date: day(date),
            price: dec(price),
            currency,
            quantity: dec(quantity),
        }
    }

    fn item(purchases: Vec<Purchase>, status: Status) -> Item {
        Item {
            name: "MacBook Pro".into(),
            purchases,
            status,
            warranty_until: None,
            note: None,
        }
    }

    fn same(amount: Decimal, _: Fiat) -> Option<Decimal> {
        Some(amount)
    }

    #[test]
    fn daily_cost_counts_the_purchase_day() {
        let laptop = item(
            vec![purchase("2026-01-01", "3650", Fiat::Cny, "1")],
            Status::InUse,
        );
        let cost = laptop.cost(day("2026-12-31"), same).unwrap();
        assert_eq!(cost.days, 365);
        assert_eq!(cost.per_day, dec("10"));
        // 同一天买入当天算 1 天。
        assert_eq!(laptop.cost(day("2026-01-01"), same).unwrap().days, 1);
    }

    #[test]
    fn selling_reduces_the_net_cost_and_stops_the_clock() {
        let sold = item(
            vec![purchase("2026-01-01", "1000", Fiat::Cny, "1")],
            Status::Sold {
                date: day("2026-01-10"),
                price: dec("400"),
                currency: Fiat::Cny,
            },
        );
        let cost = sold.cost(day("2030-01-01"), same).unwrap();
        assert_eq!(cost.net, dec("600"));
        assert_eq!(cost.days, 10);
        assert_eq!(cost.per_day, dec("60"));
        assert!(!sold.in_hand());
    }

    #[test]
    fn repurchase_metrics_need_two_purchases() {
        let food = item(
            vec![
                purchase("2026-01-01", "80", Fiat::Cny, "2"),
                purchase("2026-01-21", "90", Fiat::Cny, "2"),
                purchase("2026-02-10", "100", Fiat::Cny, "2"),
            ],
            Status::InUse,
        );
        let metrics = food.repurchase(day("2026-03-01"), same).unwrap();
        assert_eq!(metrics.count, 3);
        assert_eq!(metrics.unit_price, dec("45"));
        assert_eq!(metrics.interval_days, dec("20"));
        assert_eq!(metrics.next, day("2026-03-02"));
        assert!(
            item(
                vec![purchase("2026-01-01", "1", Fiat::Cny, "1")],
                Status::InUse
            )
            .repurchase(day("2026-03-01"), same)
            .is_none()
        );
    }

    #[test]
    fn a_missing_rate_excludes_the_item() {
        let mixed = item(
            vec![
                purchase("2026-01-01", "10", Fiat::Cny, "1"),
                purchase("2026-02-01", "10", Fiat::Usd, "1"),
            ],
            Status::InUse,
        );
        let only_cny = |amount: Decimal, currency: Fiat| (currency == Fiat::Cny).then_some(amount);
        assert!(mixed.cost(day("2026-03-01"), only_cny).is_none());
        assert!(mixed.repurchase(day("2026-03-01"), only_cny).is_none());
        assert_eq!(
            mixed
                .cost(day("2026-03-01"), |a, _| Some(a * dec("2")))
                .unwrap()
                .spent,
            dec("40")
        );
    }

    #[test]
    fn warranty_window_includes_today_and_the_last_day() {
        let mut thing = item(
            vec![purchase("2026-01-01", "1", Fiat::Cny, "1")],
            Status::InUse,
        );
        thing.warranty_until = Some(day("2026-12-20"));
        assert!(thing.warranty_soon(day("2026-11-20"), 30));
        assert!(!thing.warranty_soon(day("2026-11-19"), 30));
        assert!(thing.warranty_soon(day("2026-12-20"), 30));
        assert!(!thing.warranty_soon(day("2026-12-21"), 30));
    }

    #[test]
    fn validation_catches_bad_input() {
        assert!(item(vec![], Status::InUse).validate().is_err());
        assert!(
            item(
                vec![purchase("2026-01-01", "-1", Fiat::Cny, "1")],
                Status::InUse
            )
            .validate()
            .is_err()
        );
        assert!(
            item(
                vec![purchase("2026-01-01", "1", Fiat::Cny, "0")],
                Status::InUse
            )
            .validate()
            .is_err()
        );
        assert!(
            item(
                vec![purchase("2026-01-01", "1", Fiat::Cny, "1")],
                Status::Used {
                    date: day("2025-12-31")
                }
            )
            .validate()
            .is_err()
        );
    }
}
