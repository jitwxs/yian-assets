//! 工具数据的整体：带 id 的集合，和备份里的无 id 形式。

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Item, Liability, Plan, Subscription};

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
}

impl Collection {
    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
            && self.items.is_empty()
            && self.subscriptions.is_empty()
            && self.liabilities.is_empty()
    }
}

/// 备份里的工具数据：没有 id。订阅引用的信用卡写成它在 `liabilities` 里的下标。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    pub savings: Vec<Plan>,
    pub items: Vec<Item>,
    pub subscriptions: Vec<Subscription>,
    pub liabilities: Vec<Liability>,
}

impl Data {
    /// 导出：把订阅里的信用卡 id 换成下标。找不到的引用清空。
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
        }
    }

    /// 备份里 `tools` 段的 JSON。
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("tools data always serializes")
    }

    /// 解析 `tools` 段。四个键都必须有，且是数组。
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let Value::Object(object) = value else {
            return Err(t!("data.not_object").into_owned());
        };
        for key in ["savings", "items", "subscriptions", "liabilities"] {
            if !object.get(key).is_some_and(Value::is_array) {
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
        for key in ["savings", "items", "subscriptions", "liabilities"] {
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
        Ok(())
    }
}
