use serde::{Deserialize, Serialize};

/// 法币。余额、成本、定期都用这四种。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Fiat {
    #[serde(rename = "CNY")]
    Cny,
    #[serde(rename = "USD")]
    Usd,
    #[serde(rename = "HKD")]
    Hkd,
    #[serde(rename = "SGD")]
    Sgd,
}

impl Fiat {
    pub const ALL: [Fiat; 4] = [Self::Cny, Self::Usd, Self::Hkd, Self::Sgd];

    pub fn code(self) -> &'static str {
        match self {
            Self::Cny => "CNY",
            Self::Usd => "USD",
            Self::Hkd => "HKD",
            Self::Sgd => "SGD",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fiat| fiat.code() == code)
    }
}

/// 可记录的加密货币。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Crypto {
    #[serde(rename = "BTC")]
    Btc,
    #[serde(rename = "ETH")]
    Eth,
    #[serde(rename = "USDT")]
    Usdt,
    #[serde(rename = "USDC")]
    Usdc,
    #[serde(rename = "RLUSD")]
    Rlusd,
    #[serde(rename = "USDG")]
    Usdg,
    #[serde(rename = "SOL")]
    Sol,
    #[serde(rename = "BNB")]
    Bnb,
    #[serde(rename = "OKB")]
    Okb,
    #[serde(rename = "DOGE")]
    Doge,
}

impl Crypto {
    pub const ALL: [Crypto; 10] = [
        Self::Btc,
        Self::Eth,
        Self::Usdt,
        Self::Usdc,
        Self::Rlusd,
        Self::Usdg,
        Self::Sol,
        Self::Bnb,
        Self::Okb,
        Self::Doge,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Btc => "BTC",
            Self::Eth => "ETH",
            Self::Usdt => "USDT",
            Self::Usdc => "USDC",
            Self::Rlusd => "RLUSD",
            Self::Usdg => "USDG",
            Self::Sol => "SOL",
            Self::Bnb => "BNB",
            Self::Okb => "OKB",
            Self::Doge => "DOGE",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|crypto| crypto.code() == code)
    }
}
