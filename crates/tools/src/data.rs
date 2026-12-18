//! 工具数据的整体：带 id 的集合，和备份里的无 id 形式。

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use std::collections::HashSet;

use crate::{Contact, Gift, Item, Liability, Plan, Subscription};

/// 带数据库 id 的条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored<T> {
    pub id: i64,
    pub value: T,
}

/// 某一刻全部工具数据的副本。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub plans: Vec<Stored<Plan>>,
    pub items: Vec<Stored<Item>>,
    pub subscriptions: Vec<Stored<Subscription>>,
    pub liabilities: Vec<Stored<Liability>>,
    /// 礼金的人员。
    pub contacts: Vec<Stored<Contact>>,
    pub gifts: Vec<Stored<Gift>>,
}

impl Collection {
    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
            && self.items.is_empty()
            && self.subscriptions.is_empty()
            && self.liabilities.is_empty()
            && self.contacts.is_empty()
            && self.gifts.is_empty()
    }

    pub fn contact(&self, id: i64) -> Option<&Contact> {
        self.contacts
            .iter()
            .find(|stored| stored.id == id)
            .map(|stored| &stored.value)
    }

    /// 按名字（去掉首尾空白后完全一致）找人员。
    pub fn contact_named(&self, name: &str) -> Option<&Stored<Contact>> {
        let name = name.trim();
        self.contacts
            .iter()
            .find(|stored| stored.value.name.trim() == name)
    }
}

/// 备份里的工具数据：没有 id。订阅引用的信用卡写成它在 `liabilities` 里的下标，
/// 往来记录引用的人员写成它在 `contacts` 里的下标。
///
/// `contacts`、`gifts` 是后来加的，没有这两段的旧备份照常导入。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    pub savings: Vec<Plan>,
    pub items: Vec<Item>,
    pub subscriptions: Vec<Subscription>,
    pub liabilities: Vec<Liability>,
    #[serde(default)]
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub gifts: Vec<Gift>,
}

/// `tools` 段必须有的键。
const REQUIRED: [&str; 4] = ["savings", "items", "subscriptions", "liabilities"];
/// 可以没有、有就必须是数组的键。
const OPTIONAL: [&str; 2] = ["contacts", "gifts"];

impl Data {
    /// 导出：把订阅里的信用卡 id、往来记录里的人员 id 换成下标。找不到的信用卡引用清空，
    /// 找不到人员的往来记录不导出。
    pub fn export(collection: &Collection) -> Self {
        let subscriptions = collection
            .subscriptions
            .iter()
            .map(|stored| {
                let mut subscription = stored.value.clone();
                subscription.payment = subscription.payment.and_then(|id| {
                    collection
                        .liabilities
                        .iter()
                        .position(|liability| liability.id == id)
                        .map(|index| index as i64)
                });
                subscription
            })
            .collect();
        Self {
            savings: collection.plans.iter().map(|s| s.value.clone()).collect(),
            items: collection.items.iter().map(|s| s.value.clone()).collect(),
            subscriptions,
            liabilities: collection
                .liabilities
                .iter()
                .map(|s| s.value.clone())
                .collect(),
            contacts: collection
                .contacts
                .iter()
                .map(|s| s.value.clone())
                .collect(),
            gifts: collection
                .gifts
                .iter()
                .filter_map(|stored| {
                    let index = collection
                        .contacts
                        .iter()
                        .position(|contact| contact.id == stored.value.contact)?;
                    Some(Gift {
                        contact: index as i64,
                        ..stored.value.clone()
                    })
                })
                .collect(),
        }
    }

    /// 备份里 `tools` 段的 JSON。
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("tools data always serializes")
    }

    /// 解析 `tools` 段。四个必有的键都是数组；人员和往来可以没有。
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let Value::Object(object) = value else {
            return Err(t!("data.not_object").into_owned());
        };
        for key in REQUIRED {
            if !object.get(key).is_some_and(Value::is_array) {
                return Err(t!("data.not_array", key = key).into_owned());
            }
        }
        for key in OPTIONAL {
            if object.get(key).is_some_and(|value| !value.is_array()) {
                return Err(t!("data.not_array", key = key).into_owned());
            }
        }
        serde_path_to_error::deserialize(value).map_err(|error| {
            t!(
                "labelled",
                label = format!("tools.{}", error.path()),
                text = error.inner()
            )
            .into_owned()
        })
    }

    /// 空的 `tools` 段。
    pub fn empty_value() -> Value {
        let mut object = Map::new();
        for key in REQUIRED {
            object.insert(key.to_owned(), Value::Array(Vec::new()));
        }
        Value::Object(object)
    }

    /// 校验每一条，报出第一个问题。
    pub fn validate(&self) -> Result<(), String> {
        for plan in &self.savings {
            plan.validate()
                .map_err(|e| t!("data.plan_error", name = plan.name, error = e).into_owned())?;
        }
        for item in &self.items {
            item.validate()
                .map_err(|e| t!("data.item_error", name = item.name, error = e).into_owned())?;
        }
        for subscription in &self.subscriptions {
            subscription.validate().map_err(|e| {
                t!(
                    "data.subscription_error",
                    name = subscription.name,
                    error = e
                )
                .into_owned()
            })?;
            if let Some(index) = subscription.payment
                && !self
                    .liabilities
                    .get(usize::try_from(index).unwrap_or(usize::MAX))
                    .is_some_and(|liability| matches!(liability, Liability::CreditCard(_)))
            {
                return Err(t!("data.subscription_card", name = subscription.name).into_owned());
            }
        }
        for liability in &self.liabilities {
            liability.validate().map_err(|e| {
                t!("data.liability_error", name = liability.name(), error = e).into_owned()
            })?;
        }
        let mut names = HashSet::new();
        for contact in &self.contacts {
            contact.validate().map_err(|e| {
                t!("data.contact_error", name = contact.name, error = e).into_owned()
            })?;
            if !names.insert(contact.name.trim()) {
                return Err(t!("contact.duplicate", name = contact.name.trim()).into_owned());
            }
        }
        for gift in &self.gifts {
            let contact = usize::try_from(gift.contact)
                .ok()
                .and_then(|index| self.contacts.get(index))
                .ok_or_else(|| t!("data.gift_contact", date = gift.date).into_owned())?;
            gift.validate().map_err(|e| {
                t!(
                    "data.gift_error",
                    name = contact.name,
                    date = gift.date,
                    error = e
                )
                .into_owned()
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction, Occasion, Present, Relation};
    use ledger::Fiat;

    fn contact(name: &str) -> Contact {
        Contact {
            name: name.into(),
            relation: Relation::Friend,
            note: None,
        }
    }

    fn gift(contact: i64) -> Gift {
        Gift {
            direction: Direction::Received,
            date: "2026-01-01".parse().unwrap(),
            occasion: Occasion::Wedding,
            title: None,
            contact,
            present: Present::Cash {
                amount: 100.into(),
                currency: Fiat::Cny,
            },
            note: None,
        }
    }

    #[test]
    fn gifts_refer_to_contacts_by_index_in_backups() {
        let collection = Collection {
            contacts: vec![
                Stored {
                    id: 8,
                    value: contact("A"),
                },
                Stored {
                    id: 9,
                    value: contact("B"),
                },
            ],
            gifts: vec![
                Stored {
                    id: 20,
                    value: gift(9),
                },
                // 人员已不在，不导出。
                Stored {
                    id: 21,
                    value: gift(404),
                },
            ],
            ..Collection::default()
        };
        let data = Data::export(&collection);
        assert_eq!(data.gifts.len(), 1);
        assert_eq!(data.gifts[0].contact, 1);
        data.validate().unwrap();
        let parsed = Data::from_value(&data.to_value()).unwrap();
        assert_eq!(parsed, data);
    }

    #[test]
    fn old_backups_without_gifts_still_parse() {
        let parsed = Data::from_value(&Data::empty_value()).unwrap();
        assert!(parsed.gifts.is_empty() && parsed.contacts.is_empty());
        let mut value = Data::empty_value();
        value["gifts"] = Value::Bool(true);
        assert!(Data::from_value(&value).is_err());
    }

    #[test]
    fn validation_catches_bad_references_and_duplicate_names() {
        let mut data = Data {
            contacts: vec![contact("A")],
            gifts: vec![gift(1)],
            ..Data::default()
        };
        assert!(data.validate().is_err());
        data.gifts[0].contact = 0;
        data.validate().unwrap();
        data.contacts.push(contact(" A "));
        assert!(data.validate().is_err());
    }
}
