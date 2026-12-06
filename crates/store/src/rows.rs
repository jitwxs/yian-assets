//! 持仓和数据库行之间的映射。

use chrono::NaiveDate;
use ledger::{
    Crypto, CryptoBalance, Fiat, FundPosition, GoldBar, Holding, StockPosition, Symbol, TermDeposit,
};
use rust_decimal::Decimal;
use rust_i18n::t;

use crate::StoreError;

/// `holding` 表的一行，不含 id 和外键。
#[derive(Debug, Default)]
pub(crate) struct HoldingRow {
    pub kind: &'static str,
    pub unit: Option<String>,
    pub quantity: String,
    pub cost: Option<String>,
    pub cost_currency: Option<String>,
    pub label: Option<String>,
    pub maturity_date: Option<String>,
    pub purchase_date: Option<String>,
    pub apr: Option<String>,
    pub nav: Option<String>,
    pub nav_date: Option<String>,
    pub crypto_unit_cost: Option<String>,
}

pub(crate) fn to_row(holding: &Holding) -> HoldingRow {
    match holding {
        Holding::Fiat(balance) => HoldingRow {
            kind: "fiat",
            unit: Some(balance.currency().code().to_owned()),
            quantity: balance.amount().to_string(),
            ..Default::default()
        },
        Holding::Crypto(balance) => HoldingRow {
            kind: "crypto",
            unit: Some(balance.asset().code().to_owned()),
            quantity: balance.amount().to_string(),
            cost: balance
                .total_cost()
                .filter(|_| balance.unit_cost().is_none())
                .map(|cost| cost.to_string()),
            crypto_unit_cost: balance.unit_cost().map(|cost| cost.to_string()),
            cost_currency: balance
                .cost_currency()
                .map(|currency| currency.code().to_owned()),
            ..Default::default()
        },
        Holding::Gold(balance) => HoldingRow {
            kind: "gold",
            quantity: balance.grams().to_string(),
            ..Default::default()
        },
        Holding::GoldBar(bar) => HoldingRow {
            kind: "gold_bar",
            label: Some(bar.name().to_owned()),
            quantity: bar.grams().to_string(),
            cost: bar.cost().map(|cost| cost.to_string()),
            ..Default::default()
        },
        Holding::Stock(stock) => HoldingRow {
            kind: "stock",
            unit: Some(stock.symbol().code().to_owned()),
            quantity: stock.quantity().to_string(),
            cost: Some(stock.total_cost().to_string()),
            cost_currency: Some(stock.cost_currency().code().to_owned()),
            ..Default::default()
        },
        Holding::Fund(fund) => HoldingRow {
            kind: "fund",
            unit: Some(fund.code().to_owned()),
            label: Some(fund.name().to_owned()),
            quantity: fund.units().to_string(),
            cost: fund.total_cost().map(|cost| cost.to_string()),
            nav: Some(fund.nav().to_string()),
            nav_date: fund.nav_date().map(|date| date.to_string()),
            ..Default::default()
        },
        Holding::TermDeposit(deposit) => HoldingRow {
            kind: "term_deposit",
            unit: Some(deposit.currency().code().to_owned()),
            label: Some(deposit.name().to_owned()),
            quantity: deposit.amount().to_string(),
            maturity_date: Some(deposit.maturity_date().to_string()),
            purchase_date: deposit.purchase_date().map(|date| date.to_string()),
            apr: deposit.apr().map(|apr| apr.to_string()),
            ..Default::default()
        },
    }
}

fn corrupt(what: &str, value: &str) -> StoreError {
    StoreError::Corrupt(t!("store.unreadable", what = what, value = value).into_owned())
}

fn decimal(what: &str, value: &str) -> Result<Decimal, StoreError> {
    value.parse().map_err(|_| corrupt(what, value))
}

fn optional_decimal(what: &str, value: Option<&str>) -> Result<Option<Decimal>, StoreError> {
    value.map(|value| decimal(what, value)).transpose()
}

fn date(what: &str, value: &str) -> Result<NaiveDate, StoreError> {
    value.parse().map_err(|_| corrupt(what, value))
}

fn required<'a>(what: &str, value: Option<&'a str>) -> Result<&'a str, StoreError> {
    value.ok_or_else(|| StoreError::Corrupt(t!("store.missing", what = what).into_owned()))
}

pub(crate) fn from_row(row: &HoldingRow) -> Result<Holding, StoreError> {
    let quantity = decimal(&t!("store.field.quantity"), &row.quantity)?;
    let unit = row.unit.as_deref();
    match row.kind {
        "fiat" => {
            let code = required(&t!("store.field.currency"), unit)?;
            let currency =
                Fiat::from_code(code).ok_or_else(|| corrupt(&t!("store.field.currency"), code))?;
            Ok(Holding::fiat(currency, quantity))
        }
        "crypto" => {
            let code = required(&t!("store.field.crypto"), unit)?;
            let asset =
                Crypto::from_code(code).ok_or_else(|| corrupt(&t!("store.field.crypto"), code))?;
            let mut balance = CryptoBalance::new(asset, quantity);
            let total_cost =
                optional_decimal(&t!("store.field.crypto_total_cost"), row.cost.as_deref())?;
            let unit_cost = optional_decimal(
                &t!("store.field.crypto_unit_cost"),
                row.crypto_unit_cost.as_deref(),
            )?;
            if total_cost.is_some() && unit_cost.is_some() {
                return Err(StoreError::Corrupt(
                    t!("store.crypto_two_costs").into_owned(),
                ));
            }
            if let Some(cost) = unit_cost.or(total_cost) {
                let code = required(
                    &t!("store.field.cost_currency"),
                    row.cost_currency.as_deref(),
                )?;
                let currency = Fiat::from_code(code)
                    .ok_or_else(|| corrupt(&t!("store.field.cost_currency"), code))?;
                balance = if unit_cost.is_some() {
                    balance.with_unit_cost(cost, currency)
                } else {
                    balance.with_total_cost(cost, currency)
                };
            }
            Ok(Holding::Crypto(balance))
        }
        "gold" => Ok(Holding::gold(quantity)),
        "gold_bar" => {
            let name = required(&t!("store.field.gold_name"), row.label.as_deref())?;
            let cost = optional_decimal(&t!("store.field.gold_cost"), row.cost.as_deref())?;
            Ok(Holding::GoldBar(GoldBar::new(name, quantity, cost)))
        }
        "stock" => {
            let code = required(&t!("store.field.stock_symbol"), unit)?;
            let symbol =
                Symbol::parse(code).map_err(|_| corrupt(&t!("store.field.stock_symbol"), code))?;
            let cost = decimal(
                &t!("store.field.total_cost"),
                required(&t!("store.field.total_cost"), row.cost.as_deref())?,
            )?;
            let currency_code = required(
                &t!("store.field.cost_currency"),
                row.cost_currency.as_deref(),
            )?;
            let currency = Fiat::from_code(currency_code)
                .ok_or_else(|| corrupt(&t!("store.field.cost_currency"), currency_code))?;
            Ok(Holding::Stock(StockPosition::new(
                symbol, quantity, cost, currency,
            )))
        }
        "fund" => {
            let code = required(&t!("store.field.fund_code"), unit)?;
            let name = required(&t!("store.field.fund_name"), row.label.as_deref())?;
            let nav = decimal(
                &t!("store.field.nav"),
                required(&t!("store.field.nav"), row.nav.as_deref())?,
            )?;
            let mut fund = FundPosition::new(code, name, quantity, nav);
            if let Some(value) = row.nav_date.as_deref() {
                fund = fund.with_nav_date(date(&t!("store.field.nav_date"), value)?);
            }
            if let Some(cost) = optional_decimal(&t!("store.field.fund_cost"), row.cost.as_deref())?
            {
                fund = fund.with_total_cost(cost);
            }
            Ok(Holding::Fund(fund))
        }
        "term_deposit" => {
            let code = required(&t!("store.field.currency"), unit)?;
            let currency =
                Fiat::from_code(code).ok_or_else(|| corrupt(&t!("store.field.currency"), code))?;
            let name = required(&t!("store.field.term_name"), row.label.as_deref())?;
            let maturity = date(
                &t!("store.field.maturity"),
                required(&t!("store.field.maturity"), row.maturity_date.as_deref())?,
            )?;
            let mut deposit = TermDeposit::new(name, quantity, currency, maturity);
            if let Some(value) = row.purchase_date.as_deref() {
                deposit = deposit.with_purchase_date(date(&t!("store.field.start"), value)?);
            }
            if let Some(apr) = optional_decimal(&t!("store.field.apr"), row.apr.as_deref())? {
                deposit = deposit.with_apr(apr);
            }
            Ok(Holding::TermDeposit(deposit))
        }
        other => Err(corrupt(&t!("store.field.holding_kind"), other)),
    }
}
