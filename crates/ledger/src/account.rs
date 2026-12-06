use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::{Fiat, Holding};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Domestic,
    Overseas,
    Unclassified,
}

impl Region {
    pub const ALL: [Region; 3] = [Self::Domestic, Self::Overseas, Self::Unclassified];

    /// 稳定的存储标识，与备份文件里的写法一致。
    pub fn code(self) -> &'static str {
        match self {
            Self::Domestic => "domestic",
            Self::Overseas => "overseas",
            Self::Unclassified => "unclassified",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|region| region.code() == code)
    }

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Domestic => t!("region.domestic"),
            Self::Overseas => t!("region.overseas"),
            Self::Unclassified => t!("region.unclassified"),
        }
    }
}

/// 账户大类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Savings,
    Investment,
}

impl Category {
    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Savings => t!("category.savings"),
            Self::Investment => t!("category.investment"),
        }
    }
}

/// 账户类型，决定账户里能记录哪些持仓。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Bank,
    MobilePayment,
    ProvidentFund,
    Exchange,
    Gold,
}

impl AccountKind {
    pub const ALL: [AccountKind; 5] = [
        Self::Bank,
        Self::MobilePayment,
        Self::ProvidentFund,
        Self::Exchange,
        Self::Gold,
    ];

    /// 稳定的存储标识，与备份文件里的写法一致。
    pub fn code(self) -> &'static str {
        match self {
            Self::Bank => "bank",
            Self::MobilePayment => "mobile_payment",
            Self::ProvidentFund => "provident_fund",
            Self::Exchange => "exchange",
            Self::Gold => "gold",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    pub fn category(self) -> Category {
        match self {
            Self::Bank | Self::MobilePayment | Self::ProvidentFund => Category::Savings,
            Self::Exchange | Self::Gold => Category::Investment,
        }
    }

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Bank => t!("account_kind.bank"),
            Self::MobilePayment => t!("account_kind.mobile_payment"),
            Self::ProvidentFund => t!("account_kind.provident_fund"),
            Self::Exchange => t!("account_kind.exchange"),
            Self::Gold => t!("account_kind.gold"),
        }
    }

    /// 这个类型的账户能否记录该持仓。不能时返回原因。
    pub(crate) fn check(self, holding: &Holding) -> Result<(), String> {
        let allowed = match (self, holding) {
            (Self::Bank | Self::MobilePayment | Self::Exchange, Holding::Fiat(_)) => true,
            (Self::ProvidentFund, Holding::Fiat(balance)) => {
                if balance.currency() != Fiat::Cny {
                    return Err(t!("issue.provident_fund_cny").to_string());
                }
                true
            }
            (Self::Bank, Holding::TermDeposit(_) | Holding::Fund(_)) => true,
            (Self::Exchange, Holding::Crypto(_) | Holding::Stock(_) | Holding::Fund(_)) => true,
            (Self::Gold, Holding::Gold(_) | Holding::GoldBar(_)) => true,
            _ => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(t!(
                "issue.holding_not_allowed",
                kind = self.label(),
                holding = holding.label()
            )
            .to_string())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    name: String,
    kind: AccountKind,
    region: Region,
}

impl Account {
    pub fn new(name: impl Into<String>, kind: AccountKind, region: Region) -> Self {
        Self {
            name: name.into(),
            kind,
            region,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> AccountKind {
        self.kind
    }

    pub fn category(&self) -> Category {
        self.kind.category()
    }

    pub fn region(&self) -> Region {
        self.region
    }
}
