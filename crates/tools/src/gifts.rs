//! 礼金：人情往来。每笔记下收或送、日期、事项、人员，以及现金或物品（估值）。
//!
//! 人员单独建档，往来记录按 id 引用。汇总按人（收、送、差额）和按事项（同一天、同一类型、
//! 同一说明的记录归为一场）。物品没有估值的不计入金额，只计件数。

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::data::Stored;

/// 和人员的关系。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Family,
    Friend,
    Colleague,
    Classmate,
    Neighbor,
    Other,
}

impl Relation {
    pub const ALL: [Relation; 6] = [
        Self::Family,
        Self::Friend,
        Self::Colleague,
        Self::Classmate,
        Self::Neighbor,
        Self::Other,
    ];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Family => t!("relation.family"),
            Self::Friend => t!("relation.friend"),
            Self::Colleague => t!("relation.colleague"),
            Self::Classmate => t!("relation.classmate"),
            Self::Neighbor => t!("relation.neighbor"),
            Self::Other => t!("relation.other"),
        }
    }
}

/// 往来的人（或一家人）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub name: String,
    pub relation: Relation,
    #[serde(default)]
    pub note: Option<String>,
}

impl Contact {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t!("contact.name_required").into_owned());
        }
        Ok(())
    }
}

/// 收礼还是送礼。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Received,
    Given,
}

impl Direction {
    pub const ALL: [Direction; 2] = [Self::Received, Self::Given];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Received => t!("gift.direction.received"),
            Self::Given => t!("gift.direction.given"),
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Received => Self::Given,
            Self::Given => Self::Received,
        }
    }
}

/// 事项类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Occasion {
    Wedding,
    Birthday,
    /// 满月、百日、周岁。
    Baby,
    Housewarming,
    /// 升学、毕业。
    Study,
    Funeral,
    /// 探望病人、看望长辈。
    Visit,
    /// 春节红包、压岁钱等节日往来。
    Festival,
    Other,
}

impl Occasion {
    pub const ALL: [Occasion; 9] = [
        Self::Wedding,
        Self::Birthday,
        Self::Baby,
        Self::Housewarming,
        Self::Study,
        Self::Funeral,
        Self::Visit,
        Self::Festival,
        Self::Other,
    ];

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Wedding => t!("occasion.wedding"),
            Self::Birthday => t!("occasion.birthday"),
            Self::Baby => t!("occasion.baby"),
            Self::Housewarming => t!("occasion.housewarming"),
            Self::Study => t!("occasion.study"),
            Self::Funeral => t!("occasion.funeral"),
            Self::Visit => t!("occasion.visit"),
            Self::Festival => t!("occasion.festival"),
            Self::Other => t!("occasion.other"),
        }
    }
}

/// 礼的形式：现金，或物品（估值可不填）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Present {
    Cash {
        amount: Decimal,
        currency: Fiat,
    },
    Goods {
        name: String,
        #[serde(default)]
        value: Option<Decimal>,
        currency: Fiat,
    },
}

impl Present {
    /// 计入金额的价值：现金，或填了估值的物品。
    pub fn value(&self) -> Option<(Decimal, Fiat)> {
        match self {
            Self::Cash { amount, currency } => Some((*amount, *currency)),
            Self::Goods {
                value: Some(value),
                currency,
                ..
            } => Some((*value, *currency)),
            Self::Goods { value: None, .. } => None,
        }
    }

    pub fn currency(&self) -> Fiat {
        match self {
            Self::Cash { currency, .. } | Self::Goods { currency, .. } => *currency,
        }
    }
}

/// 一笔往来。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gift {
    pub direction: Direction,
    pub date: NaiveDate,
    pub occasion: Occasion,
    /// 事项说明，例如「表弟结婚」。
    #[serde(default)]
    pub title: Option<String>,
    /// 人员：`Contact` 的 id（备份里是人员列表的下标）。
    pub contact: i64,
    pub present: Present,
    #[serde(default)]
    pub note: Option<String>,
}

impl Gift {
    pub fn validate(&self) -> Result<(), String> {
        match &self.present {
            Present::Cash { amount, .. } => {
                crate::within_limit(*amount, &t!("field.gift_amount"))?;
                if *amount <= Decimal::ZERO {
                    return Err(t!("gift.amount_positive").into_owned());
                }
            }
            Present::Goods { name, value, .. } => {
                if name.trim().is_empty() {
                    return Err(t!("gift.goods_required").into_owned());
                }
                if let Some(value) = value {
                    crate::within_limit(*value, &t!("field.gift_value"))?;
                    if *value < Decimal::ZERO {
                        return Err(t!("gift.value_negative").into_owned());
                    }
                }
            }
        }
        Ok(())
    }

    /// 事项的名字：有说明用说明，没有用类型。
    pub fn event_name(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| self.occasion.label().into_owned())
    }
}

/// 统计的时间范围。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    All,
    Year(i32),
}

impl Period {
    pub fn contains(self, date: NaiveDate) -> bool {
        match self {
            Self::All => true,
            Self::Year(year) => date.year() == year,
        }
    }
}

/// 折成同一币种后的合计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub received: Decimal,
    pub given: Decimal,
    pub received_count: usize,
    pub given_count: usize,
    /// 没有估值的物品件数，不计入金额。
    pub unvalued: usize,
    /// 缺汇率、没折算进来的笔数。
    pub unconverted: usize,
}

impl Totals {
    /// 收 − 送。正数表示收得多。
    pub fn net(&self) -> Decimal {
        self.received - self.given
    }

    pub fn count(&self) -> usize {
        self.received_count + self.given_count
    }

    fn add(&mut self, gift: &Gift, convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>) {
        match gift.direction {
            Direction::Received => self.received_count += 1,
            Direction::Given => self.given_count += 1,
        }
        let Some((value, currency)) = gift.present.value() else {
            self.unvalued += 1;
            return;
        };
        let Some(value) = convert(value, currency) else {
            self.unconverted += 1;
            return;
        };
        match gift.direction {
            Direction::Received => self.received += value,
            Direction::Given => self.given += value,
        }
    }
}

/// 一组往来的合计。
pub fn totals<'a>(
    gifts: impl IntoIterator<Item = &'a Gift>,
    convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
) -> Totals {
    let mut totals = Totals::default();
    for gift in gifts {
        totals.add(gift, convert);
    }
    totals
}

/// 和某个人的往来。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Balance {
    pub contact: i64,
    pub totals: Totals,
    /// 最近一次往来。
    pub last: Option<NaiveDate>,
}

impl Balance {
    /// 人情差额：收 − 送。正数是对方给得多（我欠人情），负数是我给得多。
    pub fn difference(&self) -> Decimal {
        self.totals.net()
    }
}

/// 每个人的往来汇总，按人员顺序；没有往来的人也列出。
pub fn balances(
    contacts: &[Stored<Contact>],
    gifts: &[Stored<Gift>],
    period: Period,
    convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
) -> Vec<Balance> {
    contacts
        .iter()
        .map(|contact| {
            let mine: Vec<&Gift> = gifts
                .iter()
                .map(|stored| &stored.value)
                .filter(|gift| gift.contact == contact.id && period.contains(gift.date))
                .collect();
            Balance {
                contact: contact.id,
                totals: totals(mine.iter().copied(), convert),
                last: mine.iter().map(|gift| gift.date).max(),
            }
        })
        .collect()
}

/// 收到的这笔礼是否已经回过：之后（含当天）给同一个人送过礼。
pub fn returned(gift: &Gift, gifts: &[Stored<Gift>]) -> bool {
    gift.direction == Direction::Received
        && gifts.iter().any(|other| {
            other.value.direction == Direction::Given
                && other.value.contact == gift.contact
                && other.value.date >= gift.date
        })
}

/// 一场事项：同一天、同一类型、同一说明的往来。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub date: NaiveDate,
    pub occasion: Occasion,
    pub title: Option<String>,
    /// 往来记录的 id，按添加顺序。
    pub gifts: Vec<i64>,
    pub totals: Totals,
    /// 收到的礼里已经回过的笔数。
    pub returned: usize,
}

impl Event {
    pub fn name(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| self.occasion.label().into_owned())
    }

    /// 稳定的键，界面展开时用。
    pub fn key(&self) -> String {
        format!(
            "{}:{:?}:{}",
            self.date,
            self.occasion,
            self.title.as_deref().unwrap_or("")
        )
    }
}

/// 事项的归组键：日期、类型、说明。
type EventKey = (NaiveDate, Occasion, Option<String>);

/// 按事项归组，最近的在前。
pub fn events(
    gifts: &[Stored<Gift>],
    period: Period,
    convert: &impl Fn(Decimal, Fiat) -> Option<Decimal>,
) -> Vec<Event> {
    let mut groups: BTreeMap<EventKey, Vec<&Stored<Gift>>> = BTreeMap::new();
    for stored in gifts.iter().filter(|s| period.contains(s.value.date)) {
        let title = stored
            .value
            .title
            .as_ref()
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty());
        groups
            .entry((stored.value.date, stored.value.occasion, title))
            .or_default()
            .push(stored);
    }
    groups
        .into_iter()
        .rev()
        .map(|((date, occasion, title), members)| Event {
            date,
            occasion,
            title,
            gifts: members.iter().map(|stored| stored.id).collect(),
            totals: totals(members.iter().map(|stored| &stored.value), convert),
            returned: members
                .iter()
                .filter(|stored| returned(&stored.value, gifts))
                .count(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn cash(amount: i64) -> Present {
        Present::Cash {
            amount: Decimal::from(amount),
            currency: Fiat::Cny,
        }
    }

    fn gift(
        id: i64,
        direction: Direction,
        date: &str,
        contact: i64,
        present: Present,
    ) -> Stored<Gift> {
        Stored {
            id,
            value: Gift {
                direction,
                date: day(date),
                occasion: Occasion::Wedding,
                title: None,
                contact,
                present,
                note: None,
            },
        }
    }

    fn contact(id: i64, name: &str) -> Stored<Contact> {
        Stored {
            id,
            value: Contact {
                name: name.into(),
                relation: Relation::Friend,
                note: None,
            },
        }
    }

    fn same(value: Decimal, currency: Fiat) -> Option<Decimal> {
        (currency == Fiat::Cny).then_some(value)
    }

    #[test]
    fn totals_skip_unvalued_goods_and_missing_rates() {
        let gifts = [
            gift(1, Direction::Received, "2026-01-01", 1, cash(1000)),
            gift(2, Direction::Given, "2026-02-01", 1, cash(600)),
            gift(
                3,
                Direction::Received,
                "2026-03-01",
                1,
                Present::Goods {
                    name: "茶叶".into(),
                    value: None,
                    currency: Fiat::Cny,
                },
            ),
            gift(
                4,
                Direction::Given,
                "2026-03-01",
                1,
                Present::Goods {
                    name: "Wine".into(),
                    value: Some(Decimal::from(50)),
                    currency: Fiat::Usd,
                },
            ),
        ];
        let result = totals(gifts.iter().map(|s| &s.value), &same);
        assert_eq!(result.received, Decimal::from(1000));
        assert_eq!(result.given, Decimal::from(600));
        assert_eq!(result.net(), Decimal::from(400));
        assert_eq!((result.received_count, result.given_count), (2, 2));
        assert_eq!((result.unvalued, result.unconverted), (1, 1));
    }

    #[test]
    fn balances_cover_every_contact_and_respect_the_period() {
        let contacts = [contact(1, "张三"), contact(2, "李四")];
        let gifts = [
            gift(10, Direction::Received, "2025-10-01", 1, cash(1000)),
            gift(11, Direction::Given, "2026-05-01", 1, cash(800)),
        ];
        let all = balances(&contacts, &gifts, Period::All, &same);
        assert_eq!(all[0].difference(), Decimal::from(200));
        assert_eq!(all[0].last, Some(day("2026-05-01")));
        assert_eq!(all[1].totals.count(), 0);
        assert_eq!(all[1].last, None);
        let this_year = balances(&contacts, &gifts, Period::Year(2026), &same);
        assert_eq!(this_year[0].difference(), Decimal::from(-800));
    }

    #[test]
    fn a_later_gift_to_the_same_person_returns_the_favour() {
        let gifts = [
            gift(1, Direction::Received, "2025-10-01", 1, cash(1000)),
            gift(2, Direction::Received, "2025-10-01", 2, cash(500)),
            gift(3, Direction::Given, "2026-05-01", 1, cash(1000)),
            gift(4, Direction::Given, "2024-01-01", 2, cash(500)),
        ];
        assert!(returned(&gifts[0].value, &gifts));
        // 只在之前送过，不算回礼。
        assert!(!returned(&gifts[1].value, &gifts));
        assert!(!returned(&gifts[2].value, &gifts));
    }

    #[test]
    fn events_group_by_date_occasion_and_title() {
        let mut gifts = vec![
            gift(1, Direction::Received, "2025-10-01", 1, cash(1000)),
            gift(2, Direction::Received, "2025-10-01", 2, cash(500)),
            gift(3, Direction::Given, "2026-05-01", 1, cash(1000)),
            gift(4, Direction::Given, "2026-05-01", 2, cash(300)),
        ];
        gifts[0].value.title = Some(" 我的婚礼 ".into());
        gifts[1].value.title = Some("我的婚礼".into());
        gifts[3].value.occasion = Occasion::Birthday;
        let grouped = events(&gifts, Period::All, &same);
        assert_eq!(grouped.len(), 3);
        // 最近的在前；同一天的按类型排。
        assert_eq!(grouped[0].occasion, Occasion::Birthday);
        assert_eq!(grouped[1].occasion, Occasion::Wedding);
        let wedding = &grouped[2];
        assert_eq!(wedding.name(), "我的婚礼");
        assert_eq!(wedding.gifts, [1, 2]);
        assert_eq!(wedding.totals.received, Decimal::from(1500));
        assert_eq!(wedding.returned, 2);
        assert_eq!(events(&gifts, Period::Year(2025), &same).len(), 1);
    }

    #[test]
    fn validation() {
        let mut bad = gift(1, Direction::Given, "2026-01-01", 1, cash(0)).value;
        assert!(bad.validate().is_err());
        bad.present = Present::Goods {
            name: " ".into(),
            value: None,
            currency: Fiat::Cny,
        };
        assert!(bad.validate().is_err());
        bad.present = Present::Goods {
            name: "月饼".into(),
            value: None,
            currency: Fiat::Cny,
        };
        assert!(bad.validate().is_ok());
        assert!(
            Contact {
                name: "  ".into(),
                relation: Relation::Other,
                note: None
            }
            .validate()
            .is_err()
        );
    }
}
