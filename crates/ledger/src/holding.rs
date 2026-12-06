use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::{Crypto, Fiat, Symbol};

/// 法币余额。负数表示负债。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FiatBalance {
    currency: Fiat,
    #[serde(with = "rust_decimal::serde::str")]
    amount: Decimal,
}

impl FiatBalance {
    pub fn new(currency: Fiat, amount: Decimal) -> Self {
        Self { currency, amount }
    }

    pub fn currency(&self) -> Fiat {
        self.currency
    }

    pub fn amount(&self) -> Decimal {
        self.amount
    }
}

/// 加密货币数量和可选的每枚成本价。旧记录可保留原有的总成本。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CryptoBalance {
    asset: Crypto,
    #[serde(with = "rust_decimal::serde::str")]
    amount: Decimal,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    unit_cost: Option<Decimal>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    total_cost: Option<Decimal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost_currency: Option<Fiat>,
}

impl CryptoBalance {
    pub fn new(asset: Crypto, amount: Decimal) -> Self {
        Self {
            asset,
            amount,
            unit_cost: None,
            total_cost: None,
            cost_currency: None,
        }
    }

    pub fn with_total_cost(mut self, cost: Decimal, currency: Fiat) -> Self {
        self.unit_cost = None;
        self.total_cost = Some(cost);
        self.cost_currency = Some(currency);
        self
    }

    pub fn with_unit_cost(mut self, cost: Decimal, currency: Fiat) -> Self {
        self.unit_cost = Some(cost);
        self.total_cost = None;
        self.cost_currency = Some(currency);
        self
    }

    pub fn asset(&self) -> Crypto {
        self.asset
    }

    pub fn amount(&self) -> Decimal {
        self.amount
    }

    pub fn total_cost(&self) -> Option<Decimal> {
        self.total_cost
            .or_else(|| self.unit_cost?.checked_mul(self.amount))
    }

    /// 记录中保存的每枚成本价。
    pub fn unit_cost(&self) -> Option<Decimal> {
        self.unit_cost
    }

    pub fn cost_per_coin(&self) -> Option<Decimal> {
        self.unit_cost
            .or_else(|| self.total_cost?.checked_div(self.amount))
    }

    pub(crate) fn stored_total_cost(&self) -> Option<Decimal> {
        self.total_cost
    }

    pub fn cost_currency(&self) -> Option<Fiat> {
        self.cost_currency
    }
}

/// 黄金账户里按克记的数量（`GOLD`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoldBalance {
    #[serde(with = "rust_decimal::serde::str")]
    grams: Decimal,
}

impl GoldBalance {
    pub fn new(grams: Decimal) -> Self {
        Self { grams }
    }

    pub fn grams(&self) -> Decimal {
        self.grams
    }
}

/// 一件实物金。成本是购入总价（人民币），没填就不计盈亏。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoldBar {
    name: String,
    #[serde(with = "rust_decimal::serde::str")]
    grams: Decimal,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    cost: Option<Decimal>,
}

impl GoldBar {
    pub fn new(name: impl Into<String>, grams: Decimal, cost: Option<Decimal>) -> Self {
        Self {
            name: name.into(),
            grams,
            cost,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn grams(&self) -> Decimal {
        self.grams
    }

    pub fn cost(&self) -> Option<Decimal> {
        self.cost
    }
}

/// 一只股票的持仓：数量与总成本（不是均价）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StockPosition {
    symbol: Symbol,
    #[serde(with = "rust_decimal::serde::str")]
    quantity: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    total_cost: Decimal,
    cost_currency: Fiat,
}

impl StockPosition {
    pub fn new(
        symbol: Symbol,
        quantity: Decimal,
        total_cost: Decimal,
        cost_currency: Fiat,
    ) -> Self {
        Self {
            symbol,
            quantity,
            total_cost,
            cost_currency,
        }
    }

    pub fn symbol(&self) -> &Symbol {
        &self.symbol
    }

    pub fn quantity(&self) -> Decimal {
        self.quantity
    }

    pub fn total_cost(&self) -> Decimal {
        self.total_cost
    }

    pub fn cost_currency(&self) -> Fiat {
        self.cost_currency
    }
}

/// 国内公募基金（场外），用人民币计价。净值由用户在记录时填写，
/// 估值就是份额乘以这个净值；程序不联网取基金净值。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FundPosition {
    /// 6 位基金代码，例如 `110011`。
    code: String,
    name: String,
    #[serde(with = "rust_decimal::serde::str")]
    units: Decimal,
    /// 记录时的单位净值（人民币）。
    #[serde(with = "rust_decimal::serde::str")]
    nav: Decimal,
    /// 这个净值是哪天的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nav_date: Option<NaiveDate>,
    /// 总成本（人民币），没填就不计盈亏。
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    total_cost: Option<Decimal>,
}

impl FundPosition {
    pub fn new(
        code: impl Into<String>,
        name: impl Into<String>,
        units: Decimal,
        nav: Decimal,
    ) -> Self {
        Self {
            code: code.into(),
            name: name.into(),
            units,
            nav,
            nav_date: None,
            total_cost: None,
        }
    }

    pub fn with_nav_date(mut self, date: NaiveDate) -> Self {
        self.nav_date = Some(date);
        self
    }

    pub fn with_total_cost(mut self, cost: Decimal) -> Self {
        self.total_cost = Some(cost);
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn units(&self) -> Decimal {
        self.units
    }

    pub fn nav(&self) -> Decimal {
        self.nav
    }

    pub fn nav_date(&self) -> Option<NaiveDate> {
        self.nav_date
    }

    pub fn total_cost(&self) -> Option<Decimal> {
        self.total_cost
    }

    /// 人民币市值。
    pub fn value(&self) -> Decimal {
        self.units * self.nav
    }
}

/// 定期收益按单利计：本金 × 年化 × 天数 ÷ 365。
pub const DAYS_PER_YEAR: i64 = 365;

/// 银行的定期存款或理财。它是余额之外的组成部分。
///
/// 到期收益不存，由本金、年化和开始日到到期日的天数算出来。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, from = "TermDepositWire")]
pub struct TermDeposit {
    name: String,
    #[serde(with = "rust_decimal::serde::str")]
    amount: Decimal,
    currency: Fiat,
    maturity_date: NaiveDate,
    /// 开始日（起息日）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    purchase_date: Option<NaiveDate>,
    /// 年化，百分数，例如 `2.1` 表示 2.1%。
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    apr: Option<Decimal>,
}

/// 读入时的写法。除了当前字段，还接受只写了到期总收益的旧数据和 AI 回复：
/// 有开始日时换算成年化，没有就丢掉（算不出来）。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TermDepositWire {
    name: String,
    #[serde(with = "rust_decimal::serde::str")]
    amount: Decimal,
    currency: Fiat,
    maturity_date: NaiveDate,
    #[serde(default)]
    purchase_date: Option<NaiveDate>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    apr: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    expected_return: Option<Decimal>,
}

impl From<TermDepositWire> for TermDeposit {
    fn from(wire: TermDepositWire) -> Self {
        let mut deposit =
            TermDeposit::new(wire.name, wire.amount, wire.currency, wire.maturity_date);
        deposit.purchase_date = wire.purchase_date;
        deposit.apr = wire.apr.or_else(|| {
            let start = wire.purchase_date?;
            apr_for_return(
                wire.amount,
                start,
                wire.maturity_date,
                wire.expected_return?,
            )
        });
        deposit
    }
}

/// 由到期总收益反推年化（百分数，保留 4 位小数）。本金不为正或期限不足一天时算不出来。
pub fn apr_for_return(
    amount: Decimal,
    start: NaiveDate,
    maturity: NaiveDate,
    interest: Decimal,
) -> Option<Decimal> {
    let days = (maturity - start).num_days();
    if amount <= Decimal::ZERO || days <= 0 {
        return None;
    }
    let apr = interest
        .checked_mul(Decimal::ONE_HUNDRED)?
        .checked_mul(Decimal::from(DAYS_PER_YEAR))?
        .checked_div(amount.checked_mul(Decimal::from(days))?)?;
    Some(apr.round_dp(4).normalize())
}

impl TermDeposit {
    pub fn new(
        name: impl Into<String>,
        amount: Decimal,
        currency: Fiat,
        maturity_date: NaiveDate,
    ) -> Self {
        Self {
            name: name.into(),
            amount,
            currency,
            maturity_date,
            purchase_date: None,
            apr: None,
        }
    }

    pub fn with_purchase_date(mut self, date: NaiveDate) -> Self {
        self.purchase_date = Some(date);
        self
    }

    pub fn with_apr(mut self, apr: Decimal) -> Self {
        self.apr = Some(apr);
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn amount(&self) -> Decimal {
        self.amount
    }

    pub fn currency(&self) -> Fiat {
        self.currency
    }

    pub fn maturity_date(&self) -> NaiveDate {
        self.maturity_date
    }

    pub fn purchase_date(&self) -> Option<NaiveDate> {
        self.purchase_date
    }

    pub fn apr(&self) -> Option<Decimal> {
        self.apr
    }

    /// 持有到期的收益，本金币种：本金 × 年化 × 天数 ÷ 365。缺年化或开始日时为 `None`。
    pub fn expected_return(&self) -> Option<Decimal> {
        self.interest_until(self.maturity_date)
    }

    /// 从开始日起到 `date` 为止已经产生的收益，本金币种，按单利逐日计。
    /// 早于开始日为 0，晚于到期日按到期日算。缺年化或开始日时为 `None`。
    pub fn interest_until(&self, date: NaiveDate) -> Option<Decimal> {
        let apr = self.apr?;
        let end = date.min(self.maturity_date);
        let days = (end - self.purchase_date?).num_days().max(0);
        self.amount
            .checked_mul(apr)?
            .checked_mul(Decimal::from(days))?
            .checked_div(Decimal::from(100 * DAYS_PER_YEAR))
    }
}

/// 账户在某一期里的一项持仓。
///
/// 序列化为 `{"kind": "fiat", ...}`。反序列化手写：serde 对带标签的枚举会丢掉内层字段路径，
/// 这里先按 `kind` 分派，再把内层字段路径写进错误信息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Holding {
    Fiat(FiatBalance),
    Crypto(CryptoBalance),
    Gold(GoldBalance),
    GoldBar(GoldBar),
    Stock(StockPosition),
    Fund(FundPosition),
    TermDeposit(TermDeposit),
}

impl Holding {
    pub fn fiat(currency: Fiat, amount: Decimal) -> Self {
        Self::Fiat(FiatBalance::new(currency, amount))
    }

    pub fn crypto(asset: Crypto, amount: Decimal) -> Self {
        Self::Crypto(CryptoBalance::new(asset, amount))
    }

    pub fn gold(grams: Decimal) -> Self {
        Self::Gold(GoldBalance::new(grams))
    }

    /// 给用户看的类别名。
    pub fn label(&self) -> std::borrow::Cow<'static, str> {
        crate::FormKind::of(self).title()
    }

    /// 同一账户同一期里不允许重复的键。实物金和定期可以有多笔，没有键。
    pub(crate) fn unique_key(&self) -> Option<String> {
        match self {
            Self::Fiat(balance) => Some(format!("fiat:{}", balance.currency().code())),
            Self::Crypto(balance) => Some(format!("crypto:{}", balance.asset().code())),
            Self::Gold(_) => Some("gold".to_owned()),
            Self::Stock(stock) => Some(format!("stock:{}", stock.symbol())),
            Self::Fund(fund) => Some(format!("fund:{}", fund.code())),
            Self::GoldBar(_) | Self::TermDeposit(_) => None,
        }
    }
}

impl<'de> Deserialize<'de> for Holding {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        use serde_json::Value;

        let Value::Object(mut fields) = Value::deserialize(deserializer)? else {
            return Err(D::Error::custom(t!("issue.holding_not_object")));
        };
        let kind = match fields.remove("kind") {
            Some(Value::String(kind)) => kind,
            Some(_) => return Err(D::Error::custom(t!("issue.kind_not_string"))),
            None => return Err(D::Error::custom(t!("issue.kind_missing"))),
        };
        let value = Value::Object(fields);

        fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
            serde_path_to_error::deserialize(value).map_err(|error| {
                let path = error.path().to_string();
                if path == "." {
                    error.inner().to_string()
                } else {
                    t!("labelled", label = path, text = error.inner()).into_owned()
                }
            })
        }

        let holding = match kind.as_str() {
            "fiat" => parse(value).map(Self::Fiat),
            "crypto" => parse(value).map(Self::Crypto),
            "gold" => parse(value).map(Self::Gold),
            "gold_bar" => parse(value).map(Self::GoldBar),
            "stock" => parse(value).map(Self::Stock),
            "fund" => parse(value).map(Self::Fund),
            "term_deposit" => parse(value).map(Self::TermDeposit),
            other => Err(t!("issue.kind_unknown", kind = other).to_string()),
        };
        holding.map_err(D::Error::custom)
    }
}
