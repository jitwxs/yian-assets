//! 工具数据（攒钱、物品、负债、礼金）的唯一数据源。和账本分开存放，随整库备份一起导出导入。

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use rust_i18n::t;
use serde::{Serialize, de::DeserializeOwned};
use tools::{Collection, Contact, Gift, Item, Liability, Plan};

pub use tools::Stored;

use crate::storage::Storage;

const SAVINGS: &str = "savings";
const ITEMS: &str = "items";
const LIABILITIES: &str = "liabilities";
const CONTACTS: &str = "contacts";
const GIFTS: &str = "gifts";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolsEvent {
    Changed,
}

pub struct ToolsModel {
    storage: Storage,
    data: Collection,
    /// 读不懂的条目数，界面上提示，不假装没有。
    unreadable: usize,
    /// 演示数据只在内存里，不写库。
    demo: Option<i64>,
}

impl EventEmitter<ToolsEvent> for ToolsModel {}

fn parse<T: DeserializeOwned>(rows: Vec<(i64, String)>, unreadable: &mut usize) -> Vec<Stored<T>> {
    rows.into_iter()
        .filter_map(|(id, payload)| match serde_json::from_str(&payload) {
            Ok(value) => Some(Stored { id, value }),
            Err(_) => {
                *unreadable += 1;
                None
            }
        })
        .collect()
}

impl ToolsModel {
    pub fn new(storage: Storage) -> Self {
        let mut unreadable = 0;
        let load = |tool: &str| -> Vec<(i64, String)> {
            storage
                .with(|store| store.tool_items(tool))
                .and_then(Result::ok)
                .unwrap_or_default()
        };
        let data = Collection {
            plans: parse(load(SAVINGS), &mut unreadable),
            items: parse(load(ITEMS), &mut unreadable),
            liabilities: parse(load(LIABILITIES), &mut unreadable),
            contacts: parse(load(CONTACTS), &mut unreadable),
            gifts: parse(load(GIFTS), &mut unreadable),
        };
        Self {
            storage,
            data,
            unreadable,
            demo: None,
        }
    }

    pub fn global(cx: &App) -> Entity<ToolsModel> {
        cx.global::<GlobalTools>().0.clone()
    }

    /// 某一刻的全部数据副本，界面渲染时用，免得一直借着模型。
    pub fn snapshot(&self) -> Collection {
        self.data.clone()
    }

    pub fn data(&self) -> &Collection {
        &self.data
    }

    /// 读不懂的条目数。演示数据不提示。
    pub fn unreadable(&self) -> usize {
        if self.demo.is_some() {
            0
        } else {
            self.unreadable
        }
    }

    fn write<T: Serialize>(
        &mut self,
        tool: &str,
        id: Option<i64>,
        value: &T,
    ) -> Result<i64, String> {
        if let Some(next) = &mut self.demo {
            return Ok(id.unwrap_or_else(|| {
                *next += 1;
                *next
            }));
        }
        let payload = serde_json::to_string(value).map_err(|error| error.to_string())?;
        self.storage
            .with(|store| store.save_tool_item(tool, id, &payload))
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())
    }

    fn remove(&self, id: i64) -> Result<(), String> {
        if self.demo.is_some() {
            return Ok(());
        }
        self.storage
            .with(|store| store.delete_tool_item(id))
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(ToolsEvent::Changed);
        cx.notify();
    }

    fn add<T: Serialize>(
        &mut self,
        tool: &str,
        value: T,
        list: impl FnOnce(&mut Collection) -> &mut Vec<Stored<T>>,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        let id = self.write(tool, None, &value)?;
        list(&mut self.data).push(Stored { id, value });
        self.changed(cx);
        Ok(id)
    }

    fn edit<T: Serialize + Clone>(
        &mut self,
        tool: &str,
        id: i64,
        change: impl FnOnce(&mut T) -> Result<(), String>,
        validate: impl Fn(&T) -> Result<(), String>,
        list: impl Fn(&mut Collection) -> &mut Vec<Stored<T>>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let index = list(&mut self.data)
            .iter()
            .position(|stored| stored.id == id)
            .ok_or_else(|| t!("tools.entry_missing").to_string())?;
        let mut value = list(&mut self.data)[index].value.clone();
        change(&mut value)?;
        validate(&value)?;
        self.write(tool, Some(id), &value)?;
        list(&mut self.data)[index].value = value;
        self.changed(cx);
        Ok(())
    }

    fn delete<T>(
        &mut self,
        id: i64,
        list: impl FnOnce(&mut Collection) -> &mut Vec<Stored<T>>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.remove(id)?;
        list(&mut self.data).retain(|stored| stored.id != id);
        self.changed(cx);
        Ok(())
    }

    // ---- 攒钱 ----

    pub fn add_plan(&mut self, plan: Plan, cx: &mut Context<Self>) -> Result<i64, String> {
        plan.validate()?;
        self.add(SAVINGS, plan, |data| &mut data.plans, cx)
    }

    pub fn replace_plan(
        &mut self,
        id: i64,
        plan: Plan,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.edit(
            SAVINGS,
            id,
            |current| {
                *current = plan;
                Ok(())
            },
            Plan::validate,
            |data| &mut data.plans,
            cx,
        )
    }

    pub fn delete_plan(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.delete(id, |data| &mut data.plans, cx)
    }

    // ---- 物品 ----

    pub fn add_item(&mut self, item: Item, cx: &mut Context<Self>) -> Result<i64, String> {
        item.validate()?;
        self.add(ITEMS, item, |data| &mut data.items, cx)
    }

    /// 就地修改一件物品（再买一次、卖出、标记闲置……），改完重新校验。
    pub fn edit_item(
        &mut self,
        id: i64,
        change: impl FnOnce(&mut Item) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.edit(
            ITEMS,
            id,
            change,
            Item::validate,
            |data| &mut data.items,
            cx,
        )
    }

    pub fn delete_item(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.delete(id, |data| &mut data.items, cx)
    }

    // ---- 负债 ----

    /// 定期支出引用的信用卡必须存在。
    fn check_liability(&self, liability: &Liability) -> Result<(), String> {
        liability.validate()?;
        if let Liability::Recurring(recurring) = liability
            && let Some(card) = recurring.card
            && self.data.card(card).is_none()
        {
            return Err(t!("liabilities.card_missing").into_owned());
        }
        Ok(())
    }

    pub fn add_liability(
        &mut self,
        liability: Liability,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        self.check_liability(&liability)?;
        self.add(LIABILITIES, liability, |data| &mut data.liabilities, cx)
    }

    pub fn edit_liability(
        &mut self,
        id: i64,
        change: impl FnOnce(&mut Liability) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let index = self
            .data
            .liabilities
            .iter()
            .position(|stored| stored.id == id)
            .ok_or_else(|| t!("tools.entry_missing").to_string())?;
        let mut value = self.data.liabilities[index].value.clone();
        change(&mut value)?;
        self.check_liability(&value)?;
        self.write(LIABILITIES, Some(id), &value)?;
        self.data.liabilities[index].value = value;
        self.changed(cx);
        Ok(())
    }

    /// 删除一笔负债。定期支出里引用了这张卡的，清掉引用。
    pub fn delete_liability(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.remove(id)?;
        self.data.liabilities.retain(|stored| stored.id != id);
        let referring: Vec<i64> = self
            .data
            .liabilities
            .iter()
            .filter(|stored| {
                matches!(&stored.value, Liability::Recurring(recurring) if recurring.card == Some(id))
            })
            .map(|stored| stored.id)
            .collect();
        for other in referring {
            if let Some(stored) = self
                .data
                .liabilities
                .iter_mut()
                .find(|stored| stored.id == other)
                && let Liability::Recurring(recurring) = &mut stored.value
            {
                recurring.card = None;
                let value = stored.value.clone();
                self.write(LIABILITIES, Some(other), &value)?;
            }
        }
        self.changed(cx);
        Ok(())
    }

    // ---- 礼金 ----

    /// 名字不能和别的人员重复。
    fn check_contact(&self, id: Option<i64>, contact: &Contact) -> Result<(), String> {
        contact.validate()?;
        match self.data.contact_named(&contact.name) {
            Some(other) if Some(other.id) != id => {
                Err(t!("gifts.duplicate_contact", name = contact.name.trim()).into_owned())
            }
            _ => Ok(()),
        }
    }

    pub fn add_contact(&mut self, contact: Contact, cx: &mut Context<Self>) -> Result<i64, String> {
        self.check_contact(None, &contact)?;
        self.add(CONTACTS, contact, |data| &mut data.contacts, cx)
    }

    pub fn replace_contact(
        &mut self,
        id: i64,
        contact: Contact,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.check_contact(Some(id), &contact)?;
        self.edit(
            CONTACTS,
            id,
            |current| {
                *current = contact;
                Ok(())
            },
            Contact::validate,
            |data| &mut data.contacts,
            cx,
        )
    }

    /// 删除人员，连同和他的全部往来。
    pub fn delete_contact(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        let gifts: Vec<i64> = self
            .data
            .gifts
            .iter()
            .filter(|stored| stored.value.contact == id)
            .map(|stored| stored.id)
            .collect();
        for gift in gifts {
            self.remove(gift)?;
            self.data.gifts.retain(|stored| stored.id != gift);
        }
        self.remove(id)?;
        self.data.contacts.retain(|stored| stored.id != id);
        self.changed(cx);
        Ok(())
    }

    fn check_gift(&self, gift: &Gift) -> Result<(), String> {
        gift.validate()?;
        if self.data.contact(gift.contact).is_none() {
            return Err(t!("tools.entry_missing").into_owned());
        }
        Ok(())
    }

    pub fn add_gift(&mut self, gift: Gift, cx: &mut Context<Self>) -> Result<i64, String> {
        self.check_gift(&gift)?;
        self.add(GIFTS, gift, |data| &mut data.gifts, cx)
    }

    pub fn replace_gift(
        &mut self,
        id: i64,
        gift: Gift,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.check_gift(&gift)?;
        self.edit(
            GIFTS,
            id,
            |current| {
                *current = gift;
                Ok(())
            },
            Gift::validate,
            |data| &mut data.gifts,
            cx,
        )
    }

    pub fn delete_gift(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.delete(id, |data| &mut data.gifts, cx)
    }

    /// 别处已经把新数据写进本机（例如导入备份）之后，退出演示并重新读取。
    pub fn reloaded(&mut self, cx: &mut Context<Self>) {
        self.demo = None;
        self.reload();
        self.changed(cx);
    }

    /// 跟随账本的演示状态：进入时换成演示数据，退出时读回本机数据。
    pub fn sync_demo(&mut self, demo: Option<Collection>, cx: &mut Context<Self>) {
        match (demo, self.demo.is_some()) {
            (Some(data), _) => {
                self.data = data;
                self.unreadable = 0;
                self.demo = Some(1_000);
                self.changed(cx);
            }
            (None, true) => {
                self.demo = None;
                self.reload();
                self.changed(cx);
            }
            (None, false) => {}
        }
    }

    fn reload(&mut self) {
        let fresh = Self::new(self.storage.clone());
        self.data = fresh.data;
        self.unreadable = fresh.unreadable;
    }
}

struct GlobalTools(Entity<ToolsModel>);

impl Global for GlobalTools {}

pub(crate) fn install(cx: &mut App, storage: Storage) {
    let model = cx.new(|_| ToolsModel::new(storage));
    cx.set_global(GlobalTools(model));
}
