//! 用 AI 把随手记的文本整理成一期记录。
//!
//! 流程：[`prompt`] 生成提示词（含账户清单和上一期数据），用户把它连同原文交给任意 AI；
//! AI 回复一段 JSON，[`parse_reply`] 校验并转换成草稿所需的数据。程序本身不联网、不调用 AI。

use chrono::NaiveDate;
use rust_i18n::t;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{Account, AccountKind, Holding, Issue, Ledger, Position, Region, ValidationError};

/// 解析成功后的结果，由调用方放进记录草稿供用户核对。
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub date: NaiveDate,
    pub new_accounts: Vec<Account>,
    pub positions: Vec<Position>,
    /// AI 对自己做过的判断的说明，例如「把 HSBC 当作汇丰银行」。
    pub notes: Vec<String>,
    /// AI 没能转换的原文，需要用户手动处理。
    pub unresolved: Vec<String>,
}

/// 生成提示词。末尾留一个位置，由用户在自己的 AI 里把整理好的资产文本粘贴在下面。
pub fn prompt(ledger: &Ledger, today: NaiveDate) -> String {
    let mut out = t!("ai.instructions").into_owned();
    out.push_str(&format!("{today}\n\n{}\n", t!("ai.existing_accounts")));
    for account in ledger.accounts() {
        out.push_str(&format!(
            "- {} ({}, {})\n",
            account.name(),
            account.kind().code(),
            account.region().code()
        ));
    }
    out.push_str(&format!("\n{}\n", t!("ai.previous")));
    match ledger.latest() {
        Some(latest) => {
            out.push_str(&t!("ai.previous_date", date = latest.date()));
            out.push('\n');
            for position in latest.positions() {
                out.push_str(&serde_json::to_string(position).expect("a position serializes"));
                out.push('\n');
            }
        }
        None => {
            out.push_str(&t!("ai.no_previous"));
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "\n{}\n{}\n",
        t!("ai.source"),
        t!("ai.paste_below")
    ));
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    #[serde(default)]
    date: Option<NaiveDate>,
    #[serde(default)]
    new_accounts: Vec<NewAccount>,
    positions: Vec<RawPosition>,
    #[serde(default)]
    notes: Vec<String>,
    #[serde(default)]
    unresolved: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccount {
    name: String,
    kind: String,
    #[serde(default)]
    region: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPosition {
    account: String,
    #[serde(default)]
    holding: Option<Value>,
    #[serde(default)]
    unchanged: bool,
}

/// 取出回复里的 JSON 对象：容忍 Markdown 代码块和前后多余的话。
fn extract_json(reply: &str) -> Option<&str> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    (end > start).then(|| &reply[start..=end])
}

fn one_issue(path: impl Into<String>, message: impl Into<String>) -> ValidationError {
    ValidationError::new(vec![Issue::new(path, message)])
}

/// 解析 AI 的回复。`default_date` 在回复没写日期时使用。
/// 只做格式转换与账户核对；持仓内容的校验在草稿保存时统一进行。
pub fn parse_reply(
    ledger: &Ledger,
    reply: &str,
    default_date: NaiveDate,
) -> Result<Imported, ValidationError> {
    let json = extract_json(reply).ok_or_else(|| one_issue("", t!("ai.no_json")))?;
    let mut deserializer = serde_json::Deserializer::from_str(json);
    let parsed: Reply = serde_path_to_error::deserialize(&mut deserializer)
        .map_err(|error| one_issue(error.path().to_string(), error.inner().to_string()))?;

    let mut issues = Vec::new();
    let mut new_accounts = Vec::new();
    for (index, raw) in parsed.new_accounts.iter().enumerate() {
        let path = format!("new_accounts[{index}]");
        let Some(kind) = AccountKind::from_code(&raw.kind) else {
            issues.push(Issue::new(
                format!("{path}.kind"),
                t!("ai.unknown_kind", kind = raw.kind),
            ));
            continue;
        };
        let region = match raw.region.as_deref() {
            None => Region::Unclassified,
            Some(code) => match Region::from_code(code) {
                Some(region) => region,
                None => {
                    issues.push(Issue::new(
                        format!("{path}.region"),
                        t!("ai.unknown_region", code = code),
                    ));
                    continue;
                }
            },
        };
        let name = raw.name.trim();
        if name.is_empty() {
            issues.push(Issue::new(format!("{path}.name"), t!("ai.empty_name")));
            continue;
        }
        if ledger.account(name).is_some() {
            issues.push(Issue::new(
                format!("{path}.name"),
                t!("ai.account_exists", name = name),
            ));
            continue;
        }
        new_accounts.push(Account::new(name, kind, region));
    }

    // 「不变」指和这条记录之前的那一期一样；补录过去的日期时不是最新一期。
    let date = parsed.date.unwrap_or(default_date);
    let previous = ledger
        .snapshots()
        .iter()
        .rev()
        .find(|snapshot| snapshot.date() < date);
    let known = |name: &str| {
        ledger.account(name).is_some() || new_accounts.iter().any(|account| account.name() == name)
    };
    let mut positions = Vec::new();
    for (index, raw) in parsed.positions.iter().enumerate() {
        let path = format!("positions[{index}]");
        let account = raw.account.trim();
        if !known(account) {
            issues.push(Issue::new(
                format!("{path}.account"),
                t!("ai.no_account", name = account),
            ));
            continue;
        }
        match (&raw.holding, raw.unchanged) {
            (None, true) => {
                let copied: Vec<Position> = previous
                    .map(|previous| {
                        previous
                            .positions()
                            .iter()
                            .filter(|position| position.account() == account)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if copied.is_empty() {
                    issues.push(Issue::new(
                        path,
                        t!("ai.nothing_to_carry", date = date, account = account),
                    ));
                }
                positions.extend(copied);
            }
            (Some(value), false) => match convert_holding(value) {
                Ok(holding) => positions.push(Position::new(account, holding)),
                Err(message) => issues.push(Issue::new(format!("{path}.holding"), message)),
            },
            _ => issues.push(Issue::new(path, t!("ai.holding_or_unchanged"))),
        }
    }
    if !issues.is_empty() {
        return Err(ValidationError::new(issues));
    }
    Ok(Imported {
        date,
        new_accounts,
        positions,
        notes: parsed.notes,
        unresolved: parsed.unresolved,
    })
}

/// 把 AI 友好的写法转成程序的持仓，包括将单位成本换算成总成本。
fn convert_holding(value: &Value) -> Result<Holding, String> {
    let Value::Object(fields) = value else {
        return Err(t!("ai.holding_not_object").into_owned());
    };
    let mut fields: Map<String, Value> = fields.clone();
    match fields.get("kind").and_then(Value::as_str) {
        Some("stock") => fields = convert_stock(fields)?,
        Some("fund") => fields = convert_fund(fields)?,
        Some("crypto") => fields = convert_crypto(fields)?,
        _ => {}
    }
    serde_path_to_error::deserialize(Value::Object(fields)).map_err(
        |error: serde_path_to_error::Error<serde_json::Error>| {
            let path = error.path().to_string();
            if path == "." {
                error.inner().to_string()
            } else {
                t!("labelled", label = path, text = error.inner()).into_owned()
            }
        },
    )
}

fn convert_crypto(mut fields: Map<String, Value>) -> Result<Map<String, Value>, String> {
    use rust_decimal::Decimal;
    let provided = |key| fields.get(key).is_some_and(|cost| !cost.is_null());
    let unit_cost = provided("unit_cost");
    let total_cost = provided("total_cost");
    if unit_cost && total_cost {
        return Err(t!("ai.two_costs").into_owned());
    }
    let number = |fields: &Map<String, Value>, field: &str| -> Result<Decimal, String> {
        fields
            .get(field)
            .and_then(Value::as_str)
            .ok_or_else(|| t!("ai.crypto_field_string", field = field).into_owned())?
            .trim()
            .parse()
            .map_err(|_| t!("ai.not_number", field = field).into_owned())
    };
    // 总成本换算成每枚成本价，保留 10 位小数。
    let unit = if unit_cost {
        Some(number(&fields, "unit_cost")?)
    } else if total_cost {
        let total = number(&fields, "total_cost")?;
        let amount = number(&fields, "amount")?;
        if amount <= Decimal::ZERO {
            return Err(t!("ai.crypto_total_needs_amount").into_owned());
        }
        fields.remove("total_cost");
        Some(
            total
                .checked_div(amount)
                .ok_or_else(|| t!("ai.total_cost_too_large").into_owned())?
                .round_dp(10),
        )
    } else {
        None
    };
    if let Some(unit) = unit {
        if unit < Decimal::ZERO {
            return Err(t!("ai.unit_cost_negative").into_owned());
        }
        unit.checked_mul(number(&fields, "amount")?)
            .ok_or_else(|| t!("ai.total_cost_too_large").into_owned())?;
        fields.insert(
            "unit_cost".to_owned(),
            Value::String(unit.normalize().to_string()),
        );
        fields
            .entry("cost_currency")
            .or_insert_with(|| Value::String("USD".to_owned()));
    }
    Ok(fields)
}

/// 基金的每份成本乘以份额得到总成本。
fn convert_fund(mut fields: Map<String, Value>) -> Result<Map<String, Value>, String> {
    use rust_decimal::Decimal;
    if let Some(unit) = fields.remove("unit_cost") {
        if fields.contains_key("total_cost") {
            return Err(t!("ai.two_costs").into_owned());
        }
        let parse = |value: &Value, what: &str| -> Result<Decimal, String> {
            value
                .as_str()
                .ok_or_else(|| t!("ai.fund_field_string", field = what).into_owned())?
                .trim()
                .parse::<Decimal>()
                .map_err(|_| t!("ai.not_number", field = what).into_owned())
        };
        let units = parse(
            fields
                .get("units")
                .ok_or_else(|| t!("ai.fund_missing_units").into_owned())?,
            "units",
        )?;
        let total = parse(&unit, "unit_cost")? * units;
        fields.insert(
            "total_cost".to_owned(),
            Value::String(total.normalize().to_string()),
        );
    }
    Ok(fields)
}

fn convert_stock(mut fields: Map<String, Value>) -> Result<Map<String, Value>, String> {
    use rust_decimal::Decimal;
    let number = |fields: &Map<String, Value>, key: &str| -> Result<Decimal, String> {
        fields
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| t!("ai.stock_missing", field = key).into_owned())?
            .trim()
            .parse::<Decimal>()
            .map_err(|_| t!("ai.not_number", field = key).into_owned())
    };
    if let Some(unit) = fields.remove("unit_cost") {
        if fields.contains_key("total_cost") {
            return Err(t!("ai.two_costs").into_owned());
        }
        fields.insert("unit_cost".to_owned(), unit);
        let total = number(&fields, "unit_cost")? * number(&fields, "quantity")?;
        fields.remove("unit_cost");
        fields.insert(
            "total_cost".to_owned(),
            Value::String(total.normalize().to_string()),
        );
    }
    if !fields.contains_key("cost_currency") {
        let symbol = fields
            .get("symbol")
            .and_then(Value::as_str)
            .ok_or_else(|| t!("ai.stock_missing_symbol").into_owned())?;
        let symbol = crate::Symbol::parse(symbol).map_err(|error| error.to_string())?;
        fields.insert(
            "cost_currency".to_owned(),
            Value::String(symbol.trading_currency().code().to_owned()),
        );
    }
    Ok(fields)
}
