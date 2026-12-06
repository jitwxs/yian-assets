use rust_i18n::t;
use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::{Account, Holding, Issue, Snapshot, ValidationError};

/// 账本：账户注册表加按日期排序的快照。构造时校验，拿到手的一定合法。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    accounts: Vec<Account>,
    snapshots: Vec<Snapshot>,
}

impl Ledger {
    /// 校验并构造。快照会按日期升序排列。所有问题一起返回。
    pub fn new(
        accounts: Vec<Account>,
        mut snapshots: Vec<Snapshot>,
    ) -> Result<Self, ValidationError> {
        let issues = validate(&accounts, &snapshots);
        if !issues.is_empty() {
            return Err(ValidationError::new(issues));
        }
        snapshots.sort_by_key(Snapshot::date);
        Ok(Self {
            accounts,
            snapshots,
        })
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    pub fn snapshots(&self) -> &[Snapshot] {
        &self.snapshots
    }

    pub fn account(&self, name: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.name() == name)
    }

    pub fn snapshot(&self, date: NaiveDate) -> Option<&Snapshot> {
        self.snapshots
            .iter()
            .find(|snapshot| snapshot.date() == date)
    }

    pub fn latest(&self) -> Option<&Snapshot> {
        self.snapshots.last()
    }

    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty() && self.snapshots.is_empty()
    }
}

fn validate(accounts: &[Account], snapshots: &[Snapshot]) -> Vec<Issue> {
    let mut issues = Vec::new();

    let mut by_name: HashMap<&str, &Account> = HashMap::new();
    for (index, account) in accounts.iter().enumerate() {
        let path = format!("accounts[{index}]");
        if account.name().trim().is_empty() {
            issues.push(Issue::new(path, t!("issue.account_name_empty")));
        } else if by_name.insert(account.name(), account).is_some() {
            issues.push(Issue::new(
                path,
                t!("issue.account_name_duplicate", name = account.name()),
            ));
        }
    }

    let mut dates = HashSet::new();
    for snapshot in snapshots {
        let path = format!("snapshots[{}]", snapshot.date());
        if !dates.insert(snapshot.date()) {
            issues.push(Issue::new(&path, t!("issue.date_duplicate")));
        }
        if snapshot.positions().is_empty() {
            issues.push(Issue::new(&path, t!("issue.no_positions")));
        }

        let mut seen = HashSet::new();
        for (index, position) in snapshot.positions().iter().enumerate() {
            let path = format!("{path}.positions[{index}]");
            let account_name = position.account();
            let holding = position.holding();

            let Some(account) = by_name.get(account_name) else {
                issues.push(Issue::new(
                    path,
                    t!("issue.account_unknown", name = account_name),
                ));
                continue;
            };
            let mut problem = |message: String| {
                issues.push(Issue::new(
                    &path,
                    t!("labelled", label = account_name, text = message),
                ));
            };

            if let Err(reason) = account.kind().check(holding) {
                problem(reason);
                continue;
            }
            if let Some(key) = holding.unique_key()
                && !seen.insert((account_name, key))
            {
                problem(t!("issue.holding_duplicate", holding = holding.label()).to_string());
            }
            for message in check_values(holding) {
                problem(message);
            }
        }
    }
    issues
}

/// 单个数值（金额、数量、价格、净值、年化等）的绝对值上限：一万亿。
///
/// 估值要把两三个数相乘再加总，`Decimal` 溢出会直接 panic。有了这个上限，
/// 乘积最大约 1e24，远低于 `Decimal` 的上限（约 7.9e28），多次加总也不会溢出。
pub const MAX_VALUE: Decimal = Decimal::from_parts(3_567_587_328, 232, 0, false, 0);

/// 持仓里所有填写的数值，配上给用户看的名称。
fn numbers(holding: &Holding) -> Vec<(Decimal, String)> {
    let mut numbers = Vec::new();
    let mut add = |value: Option<Decimal>, what: &str| {
        if let Some(value) = value {
            numbers.push((value, what.to_owned()));
        }
    };
    match holding {
        Holding::Fiat(balance) => add(Some(balance.amount()), &t!("value.amount")),
        Holding::Crypto(balance) => {
            add(Some(balance.amount()), &t!("value.crypto_amount"));
            add(balance.unit_cost(), &t!("value.crypto_unit_cost"));
            add(balance.stored_total_cost(), &t!("value.crypto_total_cost"));
        }
        Holding::Gold(balance) => add(Some(balance.grams()), &t!("value.gold_grams")),
        Holding::GoldBar(bar) => {
            add(Some(bar.grams()), &t!("value.gold_bar_grams"));
            add(bar.cost(), &t!("value.gold_bar_cost"));
        }
        Holding::Stock(stock) => {
            add(
                Some(stock.quantity()),
                &t!("value.quantity_of", code = stock.symbol()),
            );
            add(
                Some(stock.total_cost()),
                &t!("value.total_cost_of", code = stock.symbol()),
            );
        }
        Holding::Fund(fund) => {
            add(
                Some(fund.units()),
                &t!("value.units_of", code = fund.code()),
            );
            add(Some(fund.nav()), &t!("value.nav_of", code = fund.code()));
            add(
                fund.total_cost(),
                &t!("value.total_cost_of", code = fund.code()),
            );
        }
        Holding::TermDeposit(deposit) => {
            add(Some(deposit.amount()), &t!("value.term_amount"));
            add(deposit.apr(), &t!("value.apr"));
        }
    }
    numbers
}

fn check_values(holding: &Holding) -> Vec<String> {
    let mut problems: Vec<String> = numbers(holding)
        .into_iter()
        .filter(|(value, _)| value.abs() > MAX_VALUE)
        .map(|(_, what)| t!("issue.too_large", what = what).to_string())
        .collect();
    let non_negative = |value: Decimal, what: &str, problems: &mut Vec<String>| {
        if value.is_sign_negative() && !value.is_zero() {
            problems.push(t!("issue.negative", what = what).to_string());
        }
    };
    let positive = |value: Decimal, what: &str, problems: &mut Vec<String>| {
        if value <= Decimal::ZERO {
            problems.push(t!("issue.not_positive", what = what).to_string());
        }
    };

    match holding {
        // 法币余额允许为负，表示负债。
        Holding::Fiat(_) => {}
        Holding::Crypto(balance) => {
            non_negative(balance.amount(), &t!("value.crypto_amount"), &mut problems);
            let unit_cost = balance.unit_cost();
            let total_cost = balance.stored_total_cost();
            if let Some(cost) = unit_cost {
                non_negative(cost, &t!("value.crypto_unit_cost"), &mut problems);
                if cost.checked_mul(balance.amount()).is_none() {
                    problems.push(t!("issue.crypto_total_too_large").to_string());
                }
            }
            if let Some(cost) = total_cost {
                non_negative(cost, &t!("value.crypto_total_cost"), &mut problems);
            }
            if unit_cost.is_some() && total_cost.is_some() {
                problems.push(t!("issue.crypto_cost_both").to_string());
            }
            if unit_cost.or(total_cost).is_some() != balance.cost_currency().is_some() {
                problems.push(t!("issue.crypto_cost_currency").to_string());
            }
        }
        Holding::Gold(balance) => {
            non_negative(balance.grams(), &t!("value.gold_grams"), &mut problems)
        }
        Holding::GoldBar(bar) => {
            if bar.name().trim().is_empty() {
                problems.push(t!("issue.gold_bar_name").to_string());
            }
            positive(bar.grams(), &t!("value.gold_bar_grams"), &mut problems);
            if let Some(cost) = bar.cost() {
                non_negative(cost, &t!("value.gold_bar_cost"), &mut problems);
            }
        }
        Holding::Stock(stock) => {
            positive(
                stock.quantity(),
                &t!("value.quantity_of", code = stock.symbol()),
                &mut problems,
            );
            non_negative(
                stock.total_cost(),
                &t!("value.total_cost_of", code = stock.symbol()),
                &mut problems,
            );
        }
        Holding::Fund(fund) => {
            let valid_code =
                fund.code().len() == 6 && fund.code().bytes().all(|b| b.is_ascii_digit());
            if !valid_code {
                problems.push(t!("issue.fund_code", code = fund.code()).to_string());
            }
            positive(
                fund.units(),
                &t!("value.units_of", code = fund.code()),
                &mut problems,
            );
            positive(
                fund.nav(),
                &t!("value.nav_of", code = fund.code()),
                &mut problems,
            );
            if let Some(cost) = fund.total_cost() {
                non_negative(
                    cost,
                    &t!("value.total_cost_of", code = fund.code()),
                    &mut problems,
                );
            }
        }
        Holding::TermDeposit(deposit) => {
            if deposit.name().trim().is_empty() {
                problems.push(t!("issue.term_name").to_string());
            }
            positive(deposit.amount(), &t!("value.term_amount"), &mut problems);
            if let Some(purchase) = deposit.purchase_date()
                && purchase > deposit.maturity_date()
            {
                problems.push(t!("issue.term_dates").to_string());
            }
            if let Some(apr) = deposit.apr() {
                non_negative(apr, &t!("value.apr"), &mut problems);
            }
        }
    }
    problems
}
