//! 备份文件：带版本号的 JSON，键名是英文 snake_case，数值是字符串。
//!
//! 第 3 版起，账本和工具数据（攒钱、物品、订阅、负债）在同一个文件里。
//! 工具数据的结构由 `tools` crate 负责，这里只保证 `tools` 段存在，
//! 且是由四个必有的数组（以及可选的礼金人员、往来两个数组）组成的对象，原样透传。只接受当前版本。
//!
//! 可选的 `watchlist` 段是行情页的关注列表和走势页的对比基准；没有这一段的备份照常导入。

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Account, Issue, Ledger, Snapshot, ValidationError};

pub const FORMAT: &str = "yian-backup";
pub const VERSION: u32 = 3;
/// `tools` 段必须有的四个键，每个都是数组（可为空）。
pub const TOOLS_KEYS: [&str; 4] = ["savings", "items", "subscriptions", "liabilities"];
/// `tools` 段可以没有的键（后来加的礼金），有就必须是数组。
pub const OPTIONAL_TOOLS_KEYS: [&str; 2] = ["contacts", "gifts"];

/// 解析后的备份：账本，原样透传的工具数据，以及关注列表（旧备份没有）。
#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub ledger: Ledger,
    pub tools: Value,
    pub watchlist: Option<Watchlist>,
}

/// 行情页手动关注的行情，以及走势页的对比基准。代码都是 Yahoo Finance 的。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watchlist {
    #[serde(default)]
    pub followed: Vec<WatchedQuote>,
    #[serde(default)]
    pub benchmark: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchedQuote {
    pub symbol: String,
    pub name: String,
}

/// 代码最长多少个字符，名称最长多少个字符。
const MAX_SYMBOL_CHARS: usize = 64;
const MAX_NAME_CHARS: usize = 200;

/// 空的 `tools` 段。
pub fn empty_tools() -> Value {
    Value::Object(
        TOOLS_KEYS
            .into_iter()
            .map(|key| (key.to_owned(), Value::Array(Vec::new())))
            .collect::<Map<_, _>>(),
    )
}

#[derive(Serialize)]
struct BackupRef<'a> {
    format: &'static str,
    version: u32,
    accounts: &'a [Account],
    snapshots: &'a [Snapshot],
    tools: &'a Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist: Option<&'a Watchlist>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    #[allow(dead_code)]
    format: String,
    #[allow(dead_code)]
    version: u32,
    accounts: Vec<Account>,
    snapshots: Vec<Snapshot>,
    tools: Value,
    #[serde(default)]
    watchlist: Option<Watchlist>,
}

/// 序列化为缩进的 JSON，工具数据为空。
pub fn to_json(ledger: &Ledger) -> String {
    to_json_with_tools(ledger, &empty_tools())
}

/// 序列化为缩进的 JSON，带上工具数据。
pub fn to_json_with_tools(ledger: &Ledger, tools: &Value) -> String {
    to_json_full(ledger, tools, None)
}

/// 序列化为缩进的 JSON，带上工具数据和关注列表。
pub fn to_json_full(ledger: &Ledger, tools: &Value, watchlist: Option<&Watchlist>) -> String {
    let backup = BackupRef {
        format: FORMAT,
        version: VERSION,
        accounts: ledger.accounts(),
        snapshots: ledger.snapshots(),
        tools,
        watchlist,
    };
    serde_json::to_string_pretty(&backup).expect("a ledger always serializes to JSON")
}

/// 解析并校验备份，只要账本。
pub fn from_json(text: &str) -> Result<Ledger, ValidationError> {
    parse(text).map(|backup| backup.ledger)
}

/// 解析并校验备份。格式不对、版本不对、字段未知、数值不合法都会带路径报告。
pub fn parse(text: &str) -> Result<Backup, ValidationError> {
    let value: Value = serde_json::from_str(text).map_err(|error| {
        ValidationError::new(vec![Issue::new(
            "",
            t!("backup.invalid_json", error = error),
        )])
    })?;

    // 先看格式和版本：旧版本的文件缺少 `tools`，不能让它先报「缺少字段」。
    let mut issues = Vec::new();
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        issues.push(Issue::new(
            "format",
            t!("backup.not_backup", format = FORMAT),
        ));
    }
    match value.get("version").and_then(Value::as_u64) {
        Some(version) if version == u64::from(VERSION) => {}
        Some(version) => issues.push(Issue::new(
            "version",
            t!("backup.version", version = version, supported = VERSION),
        )),
        None => issues.push(Issue::new("version", t!("backup.version_missing"))),
    }
    if !issues.is_empty() {
        return Err(ValidationError::new(issues));
    }

    let wire: Wire = serde_path_to_error::deserialize(&value).map_err(|error| {
        ValidationError::new(vec![Issue::new(
            error.path().to_string(),
            error.inner().to_string(),
        )])
    })?;
    check_tools(&wire.tools)?;
    if let Some(watchlist) = &wire.watchlist {
        check_watchlist(watchlist)?;
    }
    Ok(Backup {
        ledger: Ledger::new(wire.accounts, wire.snapshots)?,
        tools: wire.tools,
        watchlist: wire.watchlist,
    })
}

/// 代码不能为空、不能有空白；名称不能有换行或制表符（本机按行保存）；代码不能重复。
fn check_watchlist(watchlist: &Watchlist) -> Result<(), ValidationError> {
    let symbol_ok = |symbol: &str| {
        !symbol.is_empty()
            && symbol.chars().count() <= MAX_SYMBOL_CHARS
            && !symbol.chars().any(|c| c.is_whitespace() || c.is_control())
    };
    let mut issues = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, quote) in watchlist.followed.iter().enumerate() {
        let path = format!("watchlist.followed[{index}]");
        if !symbol_ok(&quote.symbol) {
            issues.push(Issue::new(
                format!("{path}.symbol"),
                t!("backup.symbol_invalid"),
            ));
        } else if !seen.insert(quote.symbol.as_str()) {
            issues.push(Issue::new(
                format!("{path}.symbol"),
                t!("backup.symbol_duplicate"),
            ));
        }
        if quote.name.trim().is_empty()
            || quote.name.chars().count() > MAX_NAME_CHARS
            || quote.name.chars().any(char::is_control)
        {
            issues.push(Issue::new(
                format!("{path}.name"),
                t!("backup.name_invalid"),
            ));
        }
    }
    if let Some(benchmark) = &watchlist.benchmark
        && !symbol_ok(benchmark)
    {
        issues.push(Issue::new(
            "watchlist.benchmark",
            t!("backup.symbol_invalid"),
        ));
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ValidationError::new(issues))
    }
}

fn check_tools(tools: &Value) -> Result<(), ValidationError> {
    let Value::Object(object) = tools else {
        return Err(ValidationError::new(vec![Issue::new(
            "tools",
            t!("backup.tools_not_object"),
        )]));
    };
    let mut issues = Vec::new();
    for key in TOOLS_KEYS {
        if !object.get(key).is_some_and(Value::is_array) {
            issues.push(Issue::new(
                format!("tools.{key}"),
                t!("backup.tools_not_array"),
            ));
        }
    }
    for key in OPTIONAL_TOOLS_KEYS {
        if object.get(key).is_some_and(|value| !value.is_array()) {
            issues.push(Issue::new(
                format!("tools.{key}"),
                t!("backup.tools_not_array"),
            ));
        }
    }
    for key in object.keys() {
        if !TOOLS_KEYS.contains(&key.as_str()) && !OPTIONAL_TOOLS_KEYS.contains(&key.as_str()) {
            issues.push(Issue::new(
                format!("tools.{key}"),
                t!("backup.unknown_field"),
            ));
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ValidationError::new(issues))
    }
}
