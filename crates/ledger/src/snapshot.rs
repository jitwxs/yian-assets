use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::Holding;

/// 某账户在某一期里的一项持仓。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    account: String,
    holding: Holding,
}

impl Position {
    pub fn new(account: impl Into<String>, holding: Holding) -> Self {
        Self {
            account: account.into(),
            holding,
        }
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn holding(&self) -> &Holding {
        &self.holding
    }
}

/// 一期快照：某一天所有账户的持仓。未出现的账户按 0 计。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    date: NaiveDate,
    positions: Vec<Position>,
}

impl Snapshot {
    pub fn new(date: NaiveDate, positions: Vec<Position>) -> Self {
        Self { date, positions }
    }

    pub fn date(&self) -> NaiveDate {
        self.date
    }

    pub fn positions(&self) -> &[Position] {
        &self.positions
    }

    /// 某个账户在这一期的全部持仓。
    pub fn holdings_of<'a>(&'a self, account: &'a str) -> impl Iterator<Item = &'a Holding> + 'a {
        self.positions
            .iter()
            .filter(move |position| position.account == account)
            .map(Position::holding)
    }
}
