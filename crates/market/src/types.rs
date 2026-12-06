use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

/// 一根日线。日期是该品种所在交易所当地的日期。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    pub date: NaiveDate,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
}

/// 最新报价。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quote {
    pub price: Decimal,
    pub as_of: DateTime<Utc>,
}

/// 一个品种的行情：日线加最新报价。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    pub symbol: String,
    /// 报价币种，例如股票的交易币种。
    pub currency: String,
    /// 按日期升序，每个日期一根。
    pub bars: Vec<Bar>,
    pub quote: Option<Quote>,
    /// 分红和拆股，按日期升序。只有股票和基金有。
    pub events: Vec<CorporateEvent>,
}

/// 公司行动：分红或拆股。日期是交易所当地的除权日。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorporateEvent {
    /// 每股现金分红，币种同行情。
    Dividend { date: NaiveDate, amount: Decimal },
    /// 拆股（合股时分子小于分母）：每 `denominator` 股变成 `numerator` 股。
    Split {
        date: NaiveDate,
        numerator: Decimal,
        denominator: Decimal,
    },
}

impl CorporateEvent {
    pub fn date(&self) -> NaiveDate {
        match self {
            Self::Dividend { date, .. } | Self::Split { date, .. } => *date,
        }
    }

    /// 同一天同一类事件视为同一件。
    pub fn same_as(&self, other: &Self) -> bool {
        self.date() == other.date()
            && matches!(
                (self, other),
                (Self::Dividend { .. }, Self::Dividend { .. })
                    | (Self::Split { .. }, Self::Split { .. })
            )
    }
}

/// A five-minute price bar kept in memory for the current local session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntradayBar {
    pub time: DateTime<Utc>,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
}

/// 代码搜索的一条结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub symbol: String,
    pub name: String,
    /// 品种类型，例如 Equity、Currency。
    pub kind: String,
    /// 交易所，例如 NASDAQ、HKSE。
    pub exchange: String,
}
