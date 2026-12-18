//! 工具数据（攒钱、物品、订阅、负债、礼金）的唯一数据源。和账本分开存放，但随备份一起导出导入。

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use rust_i18n::t;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tools::{Collection, Contact, Data, Gift, Item, Liability, Plan, Subscription};

pub use tools::Stored;

use crate::storage::Storage;

const SAVINGS: &str = "savings";
const ITEMS: &str = "items";
const SUBSCRIPTIONS: &str = "subscriptions";
const LIABILITIES: &str = "liabilities";
const CONTACTS: &str = "gift_contacts";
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
    /// 格式升级时归档保留的旧条目数，同样要提示。
    archived: usize,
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
            subscriptions: parse(load(SUBSCRIPTIONS), &mut unreadable),
            liabilities: parse(load(LIABILITIES), &mut unreadable),
            contacts: parse(load(CONTACTS), &mut unreadable),
            gifts: parse(load(GIFTS), &mut unreadable),
        };
        let archived = storage
            .with(|store| store.archived_tool_item_count())
            .and_then(Result::ok)
            .unwrap_or_default();
        Self {
            storage,
            data,
            unreadable,
            archived,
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

    /// 读不懂的条目数和归档保留的旧条目数。演示数据不提示。
    pub fn unreadable(&self) -> (usize, usize) {
        if self.demo.is_some() {
            (0, 0)
        } else {
            (self.unreadable, self.archived)
        }
    }

    /// 备份里 `tools` 段的 JSON。
    pub fn export(&self) -> Value {
        Data::export(&self.data).to_value()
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

    // ---- 订阅 ----

    pub fn add_subscription(
        &mut self,
        subscription: Subscription,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        subscription.validate()?;
        self.add(
            SUBSCRIPTIONS,
            subscription,
            |data| &mut data.subscriptions,
            cx,
        )
    }

    pub fn edit_subscription(
        &mut self,
        id: i64,
        change: impl FnOnce(&mut Subscription) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.edit(
            SUBSCRIPTIONS,
            id,
            change,
            Subscription::validate,
            |data| &mut data.subscriptions,
            cx,
        )
    }

    pub fn delete_subscription(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.delete(id, |data| &mut data.subscriptions, cx)
    }

    // ---- 负债 ----

    pub fn add_liability(
        &mut self,
        liability: Liability,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        liability.validate()?;
        self.add(LIABILITIES, liability, |data| &mut data.liabilities, cx)
    }

    pub fn edit_liability(
        &mut self,
        id: i64,
        change: impl FnOnce(&mut Liability) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.edit(
            LIABILITIES,
            id,
            change,
            Liability::validate,
            |data| &mut data.liabilities,
            cx,
        )
    }

    /// 删除一笔负债。订阅里引用了这张卡的，清掉引用。
    pub fn delete_liability(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.remove(id)?;
        self.data.liabilities.retain(|stored| stored.id != id);
        let referring: Vec<i64> = self
            .data
            .subscriptions
            .iter()
            .filter(|stored| stored.value.payment == Some(id))
            .map(|stored| stored.id)
            .collect();
        for subscription in referring {
            if let Some(stored) = self
                .data
                .subscriptions
                .iter_mut()
                .find(|stored| stored.id == subscription)
            {
                stored.value.payment = None;
                let value = stored.value.clone();
                self.write(SUBSCRIPTIONS, Some(subscription), &value)?;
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

    // ---- 整体替换（导入备份） ----

    /// 用备份里的 `tools` 段整体替换。
    pub fn replace_all(&mut self, tools: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        let prepared = PreparedTools::new(tools)?;
        self.storage
            .with(|store| store.replace_tool_items(prepared.first(), prepared.rest()))
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())?;
        self.reloaded(cx);
        Ok(())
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
        self.archived = fresh.archived;
    }
}

/// 校验并编码好、等待写入的工具数据。写入时负债和礼金人员先写，订阅里的信用卡下标、
/// 往来记录里的人员下标再映射成新 id。
pub(crate) struct PreparedTools {
    /// 先写的负债和人员，`(工具, 内容)`。
    first: Vec<(String, String)>,
    /// `first` 里负债的条数，其后是人员。
    liability_count: usize,
    rest: Vec<(&'static str, String)>,
    /// 订阅先转成 JSON 值，拿到信用卡的新 id 后只改 `payment` 字段，之后不会再编码失败。
    subscriptions: Vec<Value>,
    /// 往来记录同理，只改 `contact` 字段。
    gifts: Vec<Value>,
}

impl PreparedTools {
    pub(crate) fn new(tools: &Value) -> Result<Self, String> {
        let data = Data::from_value(tools)?;
        data.validate()?;
        let encode = |value: &dyn ErasedSerialize| value.encode();
        let mut first = Vec::new();
        for liability in &data.liabilities {
            first.push((LIABILITIES.to_owned(), encode(liability)?));
        }
        let liability_count = first.len();
        for contact in &data.contacts {
            first.push((CONTACTS.to_owned(), encode(contact)?));
        }
        let mut rest = Vec::new();
        for plan in &data.savings {
            rest.push((SAVINGS, encode(plan)?));
        }
        for item in &data.items {
            rest.push((ITEMS, encode(item)?));
        }
        let subscriptions = data
            .subscriptions
            .iter()
            .map(|subscription| {
                serde_json::to_value(subscription).map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let gifts = data
            .gifts
            .iter()
            .map(|gift| serde_json::to_value(gift).map_err(|error| error.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            first,
            liability_count,
            rest,
            subscriptions,
            gifts,
        })
    }

    /// `Store::replace_tool_items` 一类方法的 `first`：先写的负债和礼金人员。
    pub(crate) fn first(&self) -> &[(String, String)] {
        &self.first
    }

    /// 同上的 `rest`：拿到负债和人员的新 id 后生成其余条目。
    pub(crate) fn rest(&self) -> impl FnOnce(&[i64]) -> Vec<(String, String)> + '_ {
        move |all: &[i64]| {
            let split = self.liability_count.min(all.len());
            let (ids, contacts) = all.split_at(split);
            let mut rows: Vec<(String, String)> = self
                .rest
                .iter()
                .map(|(tool, payload)| ((*tool).to_owned(), payload.clone()))
                .collect();
            for subscription in &self.subscriptions {
                let mut subscription = subscription.clone();
                if let Some(object) = subscription.as_object_mut() {
                    let payment = object
                        .get("payment")
                        .and_then(Value::as_i64)
                        .and_then(|index| ids.get(usize::try_from(index).ok()?).copied());
                    object.insert(
                        "payment".to_owned(),
                        payment.map_or(Value::Null, Value::from),
                    );
                }
                rows.push((SUBSCRIPTIONS.to_owned(), subscription.to_string()));
            }
            for gift in &self.gifts {
                let mut gift = gift.clone();
                if let Some(object) = gift.as_object_mut() {
                    // 导入前已校验过下标都在范围内。
                    let contact = object
                        .get("contact")
                        .and_then(Value::as_i64)
                        .and_then(|index| contacts.get(usize::try_from(index).ok()?).copied());
                    object.insert(
                        "contact".to_owned(),
                        contact.map_or(Value::Null, Value::from),
                    );
                }
                rows.push((GIFTS.to_owned(), gift.to_string()));
            }
            rows
        }
    }
}

/// 把不同类型的条目放进同一个列表时用的序列化。
trait ErasedSerialize {
    fn encode(&self) -> Result<String, String>;
}

impl<T: Serialize> ErasedSerialize for T {
    fn encode(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|error| error.to_string())
    }
}

struct GlobalTools(Entity<ToolsModel>);

impl Global for GlobalTools {}

pub(crate) fn install(cx: &mut App, storage: Storage) {
    let model = cx.new(|_| ToolsModel::new(storage));
    cx.set_global(GlobalTools(model));
}
