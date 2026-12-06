//! 把一项持仓拆成表单字段，再把字段拼回持仓。
//!
//! 字段都是文本，用户输入到哪一步都能保存在表单里；拼回时才解析并报错。

use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_i18n::t;

use crate::{
    Crypto, CryptoBalance, Fiat, FiatBalance, FundPosition, GoldBalance, GoldBar, Holding,
    StockPosition, Symbol, TermDeposit,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormKind {
    Fiat,
    Crypto,
    Gold,
    GoldBar,
    Stock,
    Fund,
    TermDeposit,
}

impl FormKind {
    /// 文本字段的标签键，按表单顺序。
    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Fiat => &["form.amount"],
            Self::Crypto => &["form.quantity", "form.unit_cost"],
            Self::Gold => &["form.grams"],
            Self::GoldBar => &["form.name", "form.weight", "form.cost"],
            Self::Stock => &["form.symbol", "form.quantity", "form.total_cost"],
            Self::Fund => &[
                "form.symbol",
                "form.name",
                "form.units",
                "form.nav",
                "form.nav_date",
                "form.total_cost",
            ],
            Self::TermDeposit => &[
                "form.name",
                "form.principal",
                "form.start_date",
                "form.maturity",
                "form.apr",
            ],
        }
    }

    /// 文本字段的名称，按表单顺序。
    pub fn labels(self) -> Vec<std::borrow::Cow<'static, str>> {
        self.keys().iter().map(|key| t!(*key)).collect()
    }

    /// 第 `index` 个文本字段能不能留空。
    pub fn is_optional(self, index: usize) -> bool {
        matches!(
            (self, index),
            (Self::Crypto, 1) | (Self::GoldBar, 2) | (Self::Fund, 4 | 5) | (Self::TermDeposit, 4)
        )
    }

    /// 第 `index` 个文本字段是不是日期（界面用日期控件，内容仍是 `YYYY-MM-DD` 文本）。
    pub fn is_date(self, index: usize) -> bool {
        matches!((self, index), (Self::TermDeposit, 2 | 3) | (Self::Fund, 4))
    }

    /// 选择字段的名称和可选项。没有选择字段时为 `None`。
    pub fn choice(self) -> Option<(std::borrow::Cow<'static, str>, Vec<&'static str>)> {
        match self {
            Self::Fiat | Self::TermDeposit => Some((
                t!("form.currency"),
                Fiat::ALL.iter().map(|fiat| fiat.code()).collect(),
            )),
            Self::Stock => Some((
                t!("form.cost_currency"),
                Fiat::ALL.iter().map(|fiat| fiat.code()).collect(),
            )),
            Self::Crypto => Some((
                t!("form.currency"),
                Crypto::ALL.iter().map(|asset| asset.code()).collect(),
            )),
            Self::Gold | Self::GoldBar | Self::Fund => None,
        }
    }

    pub fn title(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Fiat => t!("holding.fiat"),
            Self::Crypto => t!("holding.crypto"),
            Self::Gold => t!("holding.gold"),
            Self::GoldBar => t!("holding.gold_bar"),
            Self::Stock => t!("holding.stock"),
            Self::Fund => t!("holding.fund"),
            Self::TermDeposit => t!("holding.term_deposit"),
        }
    }

    pub fn of(holding: &Holding) -> Self {
        match holding {
            Holding::Fiat(_) => Self::Fiat,
            Holding::Crypto(_) => Self::Crypto,
            Holding::Gold(_) => Self::Gold,
            Holding::GoldBar(_) => Self::GoldBar,
            Holding::Stock(_) => Self::Stock,
            Holding::Fund(_) => Self::Fund,
            Holding::TermDeposit(_) => Self::TermDeposit,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoldingForm {
    kind: FormKind,
    texts: Vec<String>,
    choice: usize,
    crypto_cost_currency: Fiat,
    // 旧记录的总成本可能无法精确换算成每枚成本价。保留原数，直到用户更改数量或成本价。
    legacy_crypto_cost: Option<(Decimal, Decimal)>,
}

fn plain(value: Decimal) -> String {
    value.normalize().to_string()
}

fn position_of<T: PartialEq>(all: &[T], value: T) -> usize {
    all.iter()
        .position(|item| *item == value)
        .unwrap_or_default()
}

impl HoldingForm {
    pub fn kind(&self) -> FormKind {
        self.kind
    }

    pub fn texts(&self) -> &[String] {
        &self.texts
    }

    pub fn set_text(&mut self, index: usize, text: impl Into<String>) {
        if let Some(slot) = self.texts.get_mut(index) {
            *slot = text.into();
        }
    }

    pub fn choice_index(&self) -> usize {
        self.choice
    }

    pub fn set_choice(&mut self, index: usize) {
        self.choice = index;
    }

    pub fn crypto_cost_currency(&self) -> Fiat {
        self.crypto_cost_currency
    }

    pub fn set_crypto_cost_currency(&mut self, currency: Fiat) {
        self.crypto_cost_currency = currency;
    }

    /// 空表单。`today` 用来给定期一个默认期限：今天开始，一年后到期。
    pub fn blank(kind: FormKind, today: NaiveDate) -> Self {
        let mut texts = vec![String::new(); kind.labels().len()];
        if kind == FormKind::TermDeposit {
            let maturity = today
                .checked_add_months(chrono::Months::new(12))
                .unwrap_or(today);
            texts[2] = today.to_string();
            texts[3] = maturity.to_string();
        }
        Self {
            kind,
            texts,
            choice: 0,
            crypto_cost_currency: Fiat::Usd,
            legacy_crypto_cost: None,
        }
    }

    pub fn from_holding(holding: &Holding) -> Self {
        let optional = |value: Option<Decimal>| value.map(plain).unwrap_or_default();
        let (texts, choice) = match holding {
            Holding::Fiat(balance) => (
                vec![plain(balance.amount())],
                position_of(&Fiat::ALL, balance.currency()),
            ),
            Holding::Crypto(balance) => (
                vec![plain(balance.amount()), optional(balance.cost_per_coin())],
                position_of(&Crypto::ALL, balance.asset()),
            ),
            Holding::Gold(balance) => (vec![plain(balance.grams())], 0),
            Holding::GoldBar(bar) => (
                vec![
                    bar.name().to_owned(),
                    plain(bar.grams()),
                    optional(bar.cost()),
                ],
                0,
            ),
            Holding::Stock(stock) => (
                vec![
                    stock.symbol().code().to_owned(),
                    plain(stock.quantity()),
                    plain(stock.total_cost()),
                ],
                position_of(&Fiat::ALL, stock.cost_currency()),
            ),
            Holding::Fund(fund) => (
                vec![
                    fund.code().to_owned(),
                    fund.name().to_owned(),
                    plain(fund.units()),
                    plain(fund.nav()),
                    fund.nav_date().map(|d| d.to_string()).unwrap_or_default(),
                    optional(fund.total_cost()),
                ],
                0,
            ),
            Holding::TermDeposit(deposit) => (
                vec![
                    deposit.name().to_owned(),
                    plain(deposit.amount()),
                    deposit
                        .purchase_date()
                        .map(|date| date.to_string())
                        .unwrap_or_default(),
                    deposit.maturity_date().to_string(),
                    optional(deposit.apr()),
                ],
                position_of(&Fiat::ALL, deposit.currency()),
            ),
        };
        Self {
            kind: FormKind::of(holding),
            texts,
            choice,
            crypto_cost_currency: match holding {
                Holding::Crypto(balance) => balance.cost_currency().unwrap_or(Fiat::Usd),
                _ => Fiat::Usd,
            },
            legacy_crypto_cost: match holding {
                Holding::Crypto(balance) => balance
                    .stored_total_cost()
                    .map(|cost| (balance.amount(), cost)),
                _ => None,
            },
        }
    }

    fn number(&self, index: usize) -> Result<Decimal, String> {
        let label = t!(self.kind.keys()[index]);
        let text = self.texts[index].trim().replace(',', "");
        if text.is_empty() {
            return Err(t!("issue.field_required", field = label).to_string());
        }
        text.parse()
            .map_err(|_| t!("issue.field_not_number", field = label).to_string())
    }

    fn optional_number(&self, index: usize) -> Result<Option<Decimal>, String> {
        if self.texts[index].trim().is_empty() {
            Ok(None)
        } else {
            self.number(index).map(Some)
        }
    }

    /// 解析成持仓。字段不合法时返回给用户看的原因。
    pub fn to_holding(&self) -> Result<Holding, String> {
        let fiat = || {
            Fiat::ALL
                .get(self.choice)
                .copied()
                .ok_or_else(|| t!("issue.choose_currency").to_string())
        };
        Ok(match self.kind {
            FormKind::Fiat => Holding::Fiat(FiatBalance::new(fiat()?, self.number(0)?)),
            FormKind::Crypto => {
                let mut balance = CryptoBalance::new(
                    Crypto::ALL
                        .get(self.choice)
                        .copied()
                        .ok_or_else(|| t!("issue.choose_currency").to_string())?,
                    self.number(0)?,
                );
                let cost = self.optional_number(1)?;
                if let Some((amount, total)) = self.legacy_crypto_cost
                    && amount == balance.amount()
                    && cost == total.checked_div(amount)
                {
                    balance = balance.with_total_cost(total, self.crypto_cost_currency);
                } else if let Some(cost) = cost {
                    balance = balance.with_unit_cost(cost, self.crypto_cost_currency);
                    if balance.total_cost().is_none() {
                        return Err(t!("issue.crypto_total_too_large").to_string());
                    }
                }
                Holding::Crypto(balance)
            }
            FormKind::Gold => Holding::Gold(GoldBalance::new(self.number(0)?)),
            FormKind::GoldBar => Holding::GoldBar(GoldBar::new(
                self.texts[0].trim(),
                self.number(1)?,
                self.optional_number(2)?,
            )),
            FormKind::Stock => Holding::Stock(StockPosition::new(
                Symbol::parse(&self.texts[0]).map_err(|error| error.to_string())?,
                self.number(1)?,
                self.number(2)?,
                fiat()?,
            )),
            FormKind::Fund => {
                let mut fund = FundPosition::new(
                    self.texts[0].trim(),
                    self.texts[1].trim(),
                    self.number(2)?,
                    self.number(3)?,
                );
                if !self.texts[4].trim().is_empty() {
                    let date: NaiveDate = self.texts[4]
                        .trim()
                        .parse()
                        .map_err(|_| t!("issue.nav_date_format").to_string())?;
                    fund = fund.with_nav_date(date);
                }
                if let Some(cost) = self.optional_number(5)? {
                    fund = fund.with_total_cost(cost);
                }
                Holding::Fund(fund)
            }
            FormKind::TermDeposit => {
                let date = |index: usize| -> Result<NaiveDate, String> {
                    let label = t!(FormKind::TermDeposit.keys()[index]);
                    let text = self.texts[index].trim();
                    if text.is_empty() {
                        return Err(t!("issue.field_required", field = label).to_string());
                    }
                    text.parse()
                        .map_err(|_| t!("issue.field_date_format", field = label).to_string())
                };
                let start = date(2)?;
                let maturity = date(3)?;
                if start >= maturity {
                    return Err(t!("issue.term_start_before").to_string());
                }
                let mut deposit =
                    TermDeposit::new(self.texts[0].trim(), self.number(1)?, fiat()?, maturity)
                        .with_purchase_date(start);
                if let Some(apr) = self.optional_number(4)? {
                    deposit = deposit.with_apr(apr);
                }
                Holding::TermDeposit(deposit)
            }
        })
    }
}

/// 持仓的身份：同一个账户里，上一期和这一期的同一项持仓共用它，用来逐项对比。
pub fn identity(holding: &Holding) -> String {
    match holding {
        Holding::Fiat(balance) => format!("fiat:{}", balance.currency().code()),
        Holding::Crypto(balance) => format!("crypto:{}", balance.asset().code()),
        Holding::Gold(_) => "gold".to_owned(),
        Holding::GoldBar(bar) => format!("bar:{}", bar.name()),
        Holding::Stock(stock) => format!("stock:{}", stock.symbol().code()),
        Holding::Fund(fund) => format!("fund:{}", fund.code()),
        // 同名的存单很常见（都叫「定期存款」），加上到期日才分得开。
        Holding::TermDeposit(deposit) => {
            format!("term:{}:{}", deposit.name(), deposit.maturity_date())
        }
    }
}

/// 持仓的主要数量：余额、数量、克数或本金。
pub fn primary_amount(holding: &Holding) -> Decimal {
    match holding {
        Holding::Fiat(balance) => balance.amount(),
        Holding::Crypto(balance) => balance.amount(),
        Holding::Gold(balance) => balance.grams(),
        Holding::GoldBar(bar) => bar.grams(),
        Holding::Stock(stock) => stock.quantity(),
        Holding::Fund(fund) => fund.units(),
        Holding::TermDeposit(deposit) => deposit.amount(),
    }
}
