//! 快照草稿：编辑一期快照时的工作副本。
//!
//! 草稿不碰账本本身。保存时用 [`Draft::build`] 生成一份新账本，
//! 并复用账本的校验，错误路径指向草稿里的持仓序号。

use chrono::NaiveDate;
use rust_i18n::t;

use crate::{Account, Holding, Ledger, Position, Snapshot, ValidationError};

#[derive(Clone, Debug)]
pub struct Draft {
    /// 正在编辑的已有快照的日期；新建时为 `None`。
    original: Option<NaiveDate>,
    date: NaiveDate,
    accounts: Vec<Account>,
    positions: Vec<Position>,
    /// 比较用的上一期。
    base: Option<Snapshot>,
    initial_date: NaiveDate,
    initial_accounts: usize,
    initial_positions: Vec<Position>,
}

impl Draft {
    /// 新建一期：复制最新一期，只改变化项。账本没有快照时返回 `None`。
    pub fn from_latest(ledger: &Ledger, date: NaiveDate) -> Option<Self> {
        let latest = ledger.latest()?;
        Some(Self::new(
            None,
            date,
            ledger.accounts().to_vec(),
            latest.positions().to_vec(),
            Some(latest.clone()),
        ))
    }

    /// 用导入的结果新建一期。比较基准是最新一期，所以导入的变化都会显示为未保存的修改。
    pub fn from_import(ledger: &Ledger, imported: &crate::ai::Imported) -> Self {
        let mut accounts = ledger.accounts().to_vec();
        accounts.extend(imported.new_accounts.iter().cloned());
        let mut draft = Self::new(
            None,
            imported.date,
            accounts,
            imported.positions.clone(),
            ledger.latest().cloned(),
        );
        draft.initial_accounts = ledger.accounts().len();
        draft.initial_positions = ledger
            .latest()
            .map(|s| s.positions().to_vec())
            .unwrap_or_default();
        draft
    }

    /// 编辑已有的一期。上一期是日期更早的最近一期。
    pub fn edit(ledger: &Ledger, date: NaiveDate) -> Option<Self> {
        let snapshot = ledger.snapshot(date)?;
        let base = ledger
            .snapshots()
            .iter()
            .rev()
            .find(|other| other.date() < date)
            .cloned();
        Some(Self::new(
            Some(date),
            date,
            ledger.accounts().to_vec(),
            snapshot.positions().to_vec(),
            base,
        ))
    }

    fn new(
        original: Option<NaiveDate>,
        date: NaiveDate,
        accounts: Vec<Account>,
        positions: Vec<Position>,
        base: Option<Snapshot>,
    ) -> Self {
        Self {
            original,
            date,
            initial_date: date,
            initial_accounts: accounts.len(),
            initial_positions: positions.clone(),
            accounts,
            positions,
            base,
        }
    }

    pub fn original(&self) -> Option<NaiveDate> {
        self.original
    }

    pub fn date(&self) -> NaiveDate {
        self.date
    }

    pub fn set_date(&mut self, date: NaiveDate) {
        self.date = date;
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    pub fn base(&self) -> Option<&Snapshot> {
        self.base.as_ref()
    }

    /// 有没有改动。
    pub fn is_dirty(&self) -> bool {
        self.date != self.initial_date
            || self.accounts.len() != self.initial_accounts
            || self.positions != self.initial_positions
    }

    /// 某个账户的持仓，连同它在草稿里的序号。
    pub fn holdings_of<'a>(
        &'a self,
        account: &'a str,
    ) -> impl Iterator<Item = (usize, &'a Holding)> + 'a {
        self.positions
            .iter()
            .enumerate()
            .filter(move |(_, position)| position.account() == account)
            .map(|(index, position)| (index, position.holding()))
    }

    pub fn position(&self, index: usize) -> Option<&Position> {
        self.positions.get(index)
    }

    /// 该账户在上一期的持仓。
    pub fn base_holdings_of<'a>(&'a self, account: &'a str) -> Vec<&'a Holding> {
        self.base
            .as_ref()
            .map(|base| base.holdings_of(account).collect())
            .unwrap_or_default()
    }

    /// 替换一项持仓。序号不存在时什么也不做。
    pub fn set_holding(&mut self, index: usize, holding: Holding) {
        if let Some(position) = self.positions.get_mut(index) {
            *position = Position::new(position.account().to_owned(), holding);
        }
    }

    /// 给账户添加一项持仓，返回它的序号。
    pub fn add_holding(&mut self, account: &str, holding: Holding) -> usize {
        // 放在该账户已有持仓的后面，保持同一账户的持仓挨在一起。
        let at = self
            .positions
            .iter()
            .rposition(|position| position.account() == account)
            .map_or(self.positions.len(), |last| last + 1);
        self.positions.insert(at, Position::new(account, holding));
        at
    }

    pub fn remove_holding(&mut self, index: usize) {
        if index < self.positions.len() {
            self.positions.remove(index);
        }
    }

    /// 新增账户。名称为空或重复时返回原因。
    pub fn add_account(&mut self, account: Account) -> Result<(), String> {
        let name = account.name().trim();
        if name.is_empty() {
            return Err(t!("issue.account_name_empty").to_string());
        }
        if self.accounts.iter().any(|existing| existing.name() == name) {
            return Err(t!("issue.account_exists", name = name).to_string());
        }
        self.accounts
            .push(Account::new(name, account.kind(), account.region()));
        Ok(())
    }

    /// 把草稿并入账本，生成新账本。没通过校验时返回全部问题。
    pub fn build(&self, ledger: &Ledger) -> Result<Ledger, ValidationError> {
        let mut snapshots: Vec<Snapshot> = ledger
            .snapshots()
            .iter()
            .filter(|snapshot| Some(snapshot.date()) != self.original)
            .cloned()
            .collect();
        snapshots.push(Snapshot::new(self.date, self.positions.clone()));
        Ledger::new(self.accounts.clone(), snapshots)
    }

    /// 校验问题路径里的持仓序号（`...positions[3]` 的 3）。
    pub fn position_index(path: &str) -> Option<usize> {
        let rest = path.split("positions[").nth(1)?;
        rest.split(']').next()?.parse().ok()
    }
}

/// 从账本里删掉一期。至少要保留一期。
pub fn without_snapshot(ledger: &Ledger, date: NaiveDate) -> Result<Ledger, String> {
    if ledger.snapshot(date).is_none() {
        return Err(t!("issue.snapshot_missing", date = date).to_string());
    }
    if ledger.snapshots().len() <= 1 {
        return Err(t!("issue.last_snapshot").to_string());
    }
    let snapshots = ledger
        .snapshots()
        .iter()
        .filter(|snapshot| snapshot.date() != date)
        .cloned()
        .collect();
    Ledger::new(ledger.accounts().to_vec(), snapshots).map_err(|error| error.to_string())
}
