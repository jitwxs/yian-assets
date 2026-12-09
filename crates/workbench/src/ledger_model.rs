use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use ledger::{Ledger, ValidationError, backup, demo};
use rust_i18n::t;

use crate::storage::Storage;
use crate::tools_model::PreparedTools;

/// 界面此刻在看哪份账本。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataSource {
    /// 本机还没有账本。
    Empty,
    /// 本机账本。
    Saved,
    /// 演示数据，只在内存里。
    Demo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerEvent {
    Changed,
}

#[derive(Debug)]
pub enum ImportError {
    /// 文件内容不合法。
    Invalid(ValidationError),
    /// 账本合法，但攒钱、物品、订阅、负债的数据不合法。
    InvalidTools(String),
    /// 合法，但没能存进本机。
    Storage(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub accounts: usize,
    pub snapshots: usize,
    /// 备份里的关注列表和对比基准；旧备份没有。
    pub watchlist: Option<backup::Watchlist>,
    pub full: bool,
}

const KEPT_BACKUPS: usize = 5;
const LAST_BACKUP_KEY: &str = "last_backup_at";

/// 账本的唯一数据源：本机账本，加上可选的演示数据。
pub struct LedgerModel {
    storage: Storage,
    saved: Ledger,
    demo: Option<Ledger>,
    /// 读不到或读不懂本机数据时的原因。有它就拒绝写入，避免盖掉可能还能救回的数据。
    problem: Option<String>,
    /// 正在看的账本每变一次加一，供估值缓存判断是否过期。
    revision: u64,
}

impl EventEmitter<LedgerEvent> for LedgerModel {}

impl LedgerModel {
    pub fn new(storage: Storage) -> Self {
        let mut problem = storage.problem().map(str::to_owned);
        let mut saved = Ledger::default();
        if problem.is_none() {
            match storage.with(|store| store.load_ledger()) {
                Some(Ok(ledger)) => saved = ledger,
                Some(Err(error)) => problem = Some(error.to_string()),
                None => problem = Some(t!("error.storage_unavailable").to_string()),
            }
        }
        Self {
            storage,
            saved,
            demo: None,
            problem,
            revision: 0,
        }
    }

    pub fn global(cx: &App) -> Entity<LedgerModel> {
        cx.global::<GlobalLedger>().0.clone()
    }

    pub fn source(&self) -> DataSource {
        if self.demo.is_some() {
            DataSource::Demo
        } else if self.saved.is_empty() {
            DataSource::Empty
        } else {
            DataSource::Saved
        }
    }

    /// 正在看的账本：演示数据优先。
    pub fn ledger(&self) -> &Ledger {
        self.demo.as_ref().unwrap_or(&self.saved)
    }

    /// 本机账本，不含演示数据。导出、替换、清空都只作用于它。
    pub fn saved(&self) -> &Ledger {
        &self.saved
    }

    pub fn has_saved_ledger(&self) -> bool {
        !self.saved.is_empty()
    }

    /// 本机存着账本或工具数据（不看演示）。清空只对这些有意义。
    pub fn has_saved_data(&self) -> bool {
        self.has_saved_ledger()
            || self
                .storage
                .with(|store| store.has_tool_items().unwrap_or(false))
                .unwrap_or(false)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        cx.emit(LedgerEvent::Changed);
        cx.notify();
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn start_demo(&mut self, cx: &mut Context<Self>) {
        self.demo = Some(demo::ledger());
        self.changed(cx);
    }

    pub fn exit_demo(&mut self, cx: &mut Context<Self>) {
        if self.demo.take().is_some() {
            self.changed(cx);
        }
    }

    /// 解析一份备份，在一个事务里替换本机账本和工具数据。成功时结束演示；
    /// 任何一步失败，本机数据都保持原样。工具数据写进了数据库，调用方随后要让
    /// `ToolsModel` 重新读取。
    pub fn import(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<ImportSummary, ImportError> {
        if serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|value| {
                value
                    .get("format")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .as_deref()
            == Some("yian-full-backup")
        {
            let (backup, staged) = store::Store::stage_full_json(text)
                .map_err(|error| ImportError::InvalidTools(error.to_string()))?;
            let imported = staged
                .load_ledger()
                .map_err(|error| ImportError::InvalidTools(error.to_string()))?;
            let summary = ImportSummary {
                accounts: imported.accounts().len(),
                snapshots: imported.snapshots().len(),
                watchlist: None,
                full: true,
            };
            if let Some(problem) = &self.problem {
                return Err(ImportError::Storage(problem.clone()));
            }
            let backup_dir = self.storage.backup_dir().map(ToOwned::to_owned);
            self.storage
                .with(|store| {
                    if let Some(directory) = &backup_dir {
                        store.rotate_backup(directory, KEPT_BACKUPS)?;
                    }
                    store.apply_full(&backup)
                })
                .ok_or_else(|| ImportError::Storage(t!("error.storage_unavailable").to_string()))?
                .map_err(|error| ImportError::Storage(error.to_string()))?;
            self.saved = imported;
            self.demo = None;
            return Ok(summary);
        }
        let backup = ledger::import_backup(text).map_err(ImportError::Invalid)?;
        let tools = PreparedTools::new(&backup.tools).map_err(ImportError::InvalidTools)?;
        let imported = backup.ledger;
        let summary = ImportSummary {
            accounts: imported.accounts().len(),
            snapshots: imported.snapshots().len(),
            watchlist: backup.watchlist,
            full: false,
        };
        self.commit(imported, Some(&tools))
            .map_err(ImportError::Storage)?;
        self.demo = None;
        self.changed(cx);
        Ok(summary)
    }

    pub(crate) fn finish_full_import(&mut self, cx: &mut Context<Self>) {
        self.changed(cx);
    }

    pub(crate) fn export_full(&self) -> Result<String, String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        self.storage
            .with(|store| store.export_full_json())
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())
    }

    /// 保存编辑后的账本。演示数据只在内存里，不能保存。
    pub fn save(&mut self, new: Ledger, cx: &mut Context<Self>) -> Result<(), String> {
        if self.demo.is_some() {
            return Err(t!("error.demo_readonly").to_string());
        }
        self.commit(new, None)?;
        self.changed(cx);
        Ok(())
    }

    /// 清空本机账本和全部工具数据，在一个事务里完成。
    pub fn clear(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let tools = PreparedTools::new(&tools::Data::empty_value())?;
        self.commit(Ledger::default(), Some(&tools))?;
        self.changed(cx);
        Ok(())
    }

    /// 导出本机账本，连同工具数据和关注列表；空账本也可备份。
    pub fn export(
        &self,
        tools: &serde_json::Value,
        watchlist: &backup::Watchlist,
    ) -> Option<String> {
        self.problem
            .is_none()
            .then(|| backup::to_json_full(&self.saved, tools, Some(watchlist)))
    }

    /// 上一次导出备份的日期。没导出过为 `None`。
    pub fn last_backup(&self) -> Option<chrono::NaiveDate> {
        self.storage
            .with(|store| store.meta(LAST_BACKUP_KEY).ok().flatten())
            .flatten()
            .and_then(|text| text.parse().ok())
    }

    /// 记下刚导出过备份，供「该备份了」的提醒使用。
    pub fn record_export(&self) {
        let today = chrono::Local::now().date_naive().to_string();
        let _ = self
            .storage
            .with(|store| store.set_meta(LAST_BACKUP_KEY, &today));
    }

    /// 替换本机账本，给了 `tools` 就连工具数据一起替换。本机已有账本或工具数据时，
    /// 先留一份整库副本；失败则内存里的账本也不变。
    fn commit(&mut self, new: Ledger, tools: Option<&PreparedTools>) -> Result<(), String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        let had_ledger = self.has_saved_ledger();
        let backup_dir = self.storage.backup_dir().map(ToOwned::to_owned);
        self.storage
            .with(|store| {
                let replaces_tools = tools.is_some() && store.has_tool_items()?;
                if (had_ledger || replaces_tools)
                    && let Some(directory) = &backup_dir
                {
                    store.rotate_backup(directory, KEPT_BACKUPS)?;
                }
                match tools {
                    Some(tools) => {
                        store.replace_ledger_and_tools(&new, tools.first(), tools.rest())
                    }
                    None => store.replace_ledger(&new),
                }
            })
            .ok_or_else(|| t!("error.storage_unavailable").to_string())?
            .map_err(|error| error.to_string())?;
        self.saved = new;
        Ok(())
    }
}

struct GlobalLedger(Entity<LedgerModel>);

impl Global for GlobalLedger {}

pub(crate) fn install(cx: &mut App, storage: Storage) {
    let model = cx.new(|_| LedgerModel::new(storage));
    cx.set_global(GlobalLedger(model));
}
