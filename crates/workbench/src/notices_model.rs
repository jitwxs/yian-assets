//! 通知的数据源：落库的到期提醒，只增不删。

use chrono::NaiveDate;
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use ledger::Fiat;
use store::NoticeRow;
use tools::{Candidate, Notice, NoticeKind};

use crate::storage::Storage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticesEvent {
    Changed,
}

pub struct NoticesModel {
    storage: Storage,
    notices: Vec<Notice>,
}

impl EventEmitter<NoticesEvent> for NoticesModel {}

fn to_row(notice: &Notice) -> NoticeRow {
    NoticeRow {
        key: notice.key.clone(),
        kind: notice.kind.code().to_owned(),
        source: notice.source.clone(),
        title: notice.title.clone(),
        amount: notice.amount.map(|amount| amount.to_string()),
        currency: notice.currency.map(|fiat| fiat.code().to_owned()),
        due: notice.due.to_string(),
        created: notice.created.to_string(),
        resolved: notice.resolved.map(|date| date.to_string()),
        orphaned: notice.orphaned,
    }
}

fn from_row(row: NoticeRow) -> Option<Notice> {
    let date = |text: &str| text.parse::<NaiveDate>().ok();
    Some(Notice {
        kind: NoticeKind::from_code(&row.kind)?,
        amount: match row.amount {
            Some(text) => Some(text.parse().ok()?),
            None => None,
        },
        currency: match row.currency {
            Some(code) => Some(Fiat::from_code(&code)?),
            None => None,
        },
        due: date(&row.due)?,
        created: date(&row.created)?,
        resolved: match row.resolved {
            Some(text) => Some(date(&text)?),
            None => None,
        },
        key: row.key,
        source: row.source,
        title: row.title,
        orphaned: row.orphaned,
    })
}

impl NoticesModel {
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        *self = Self::new(self.storage.clone());
        cx.emit(NoticesEvent::Changed);
        cx.notify();
    }
    pub fn new(storage: Storage) -> Self {
        let notices = storage
            .with(|store| store.notices())
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .filter_map(from_row)
            .collect();
        Self { storage, notices }
    }

    pub fn global(cx: &App) -> Entity<NoticesModel> {
        cx.global::<GlobalNotices>().0.clone()
    }

    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    /// 计入角标的条数。
    pub fn count(&self, today: NaiveDate) -> usize {
        tools::unresolved_count(&self.notices, today)
    }

    /// 按当前来源同步。有变化才写库、才通知。
    pub fn sync(
        &mut self,
        candidates: &[Candidate],
        alive: &std::collections::HashSet<String>,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) {
        let changed = tools::sync(&self.notices, candidates, alive, today);
        if changed.is_empty() {
            return;
        }
        let rows: Vec<NoticeRow> = changed.iter().map(to_row).collect();
        // 写不进库时仍然在内存里更新，本次运行的角标是对的。
        self.storage.with(|store| store.save_notices(&rows));
        tools::apply(&mut self.notices, changed);
        cx.emit(NoticesEvent::Changed);
        cx.notify();
    }

    /// 替换账本和工具数据时清空，历史从此重新累积。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.storage.with(|store| store.clear_notices());
        if !self.notices.is_empty() {
            self.notices.clear();
            cx.emit(NoticesEvent::Changed);
            cx.notify();
        }
    }
}

struct GlobalNotices(Entity<NoticesModel>);

impl Global for GlobalNotices {}

pub(crate) fn install(cx: &mut App, storage: Storage) {
    let model = cx.new(|_| NoticesModel::new(storage));
    cx.set_global(GlobalNotices(model));
}
