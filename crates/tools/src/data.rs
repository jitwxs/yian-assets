//! 工具数据的整体：带数据库 id 的集合。

use crate::{Contact, CreditCard, Gift, Item, Liability, Plan};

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
    pub liabilities: Vec<Stored<Liability>>,
    /// 礼金的人员。
    pub contacts: Vec<Stored<Contact>>,
    pub gifts: Vec<Stored<Gift>>,
}

impl Collection {
    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
            && self.items.is_empty()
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

    /// 负债里 id 为 `id` 的信用卡。
    pub fn card(&self, id: i64) -> Option<&CreditCard> {
        self.liabilities
            .iter()
            .find_map(|stored| match &stored.value {
                Liability::CreditCard(card) if stored.id == id => Some(card),
                _ => None,
            })
    }
}
