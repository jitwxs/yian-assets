//! 账本领域模型：账户、快照、持仓，以及它们的校验和备份格式。
//!
//! 这个 crate 不依赖 UI 和网络，也不做文件读写。

rust_i18n::i18n!("locales", fallback = "en");

mod account;
pub mod ai;
pub mod backup;
pub mod demo;
mod draft;
mod form;
mod holding;
mod issue;
mod ledger;
mod snapshot;
mod symbol;
mod units;

pub use account::{Account, AccountKind, Category, Region};
pub use draft::{Draft, without_snapshot};
pub use form::{FormKind, HoldingForm, identity, primary_amount};
pub use holding::{
    CryptoBalance, FiatBalance, FundPosition, GoldBalance, GoldBar, Holding, StockPosition,
    TermDeposit,
};
pub use issue::{Issue, ValidationError};
pub use ledger::{Ledger, MAX_VALUE};
pub use snapshot::{Position, Snapshot};
pub use symbol::{Market, Symbol, SymbolError};
pub use units::{Crypto, Fiat};

/// 导入备份，只要账本。
pub fn import(text: &str) -> Result<Ledger, ValidationError> {
    import_backup(text).map(|backup| backup.ledger)
}

/// 导入备份，同时返回其中的工具数据。
pub fn import_backup(text: &str) -> Result<backup::Backup, ValidationError> {
    backup::parse(text)
}
