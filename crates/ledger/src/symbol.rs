use rust_i18n::t;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 支持的股票市场。其他市场（沪深、北交所等）不支持。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Market {
    Us,
    HongKong,
    Singapore,
}

impl Market {
    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Us => t!("market.us"),
            Self::HongKong => t!("market.hong_kong"),
            Self::Singapore => t!("market.singapore"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SymbolError {
    Empty,
    UnsupportedMarket(String),
    Malformed(String),
}

impl fmt::Display for SymbolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str(&t!("issue.symbol_empty")),
            Self::UnsupportedMarket(code) => {
                formatter.write_str(&t!("issue.symbol_market", code = code))
            }
            Self::Malformed(code) => {
                formatter.write_str(&t!("issue.symbol_malformed", code = code))
            }
        }
    }
}

impl std::error::Error for SymbolError {}

/// 规范化后的股票代码，同时也是 Yahoo Finance 的代码。
///
/// - 美股：`AAPL`、`BRK-B`
/// - 港股：`0700.HK`（至少 4 位数字）
/// - 新交所：`D05.SI`
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Symbol {
    code: String,
    market: Market,
}

impl Symbol {
    pub fn parse(input: &str) -> Result<Self, SymbolError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(SymbolError::Empty);
        }
        let upper = input.to_ascii_uppercase();
        let malformed = || SymbolError::Malformed(input.to_owned());

        let (body, suffix) = match upper.rsplit_once('.') {
            Some((body, suffix)) => (body, Some(suffix)),
            None => (upper.as_str(), None),
        };

        match suffix {
            None => {
                if !is_us_ticker(body) {
                    return Err(malformed());
                }
                Ok(Self {
                    code: body.to_owned(),
                    market: Market::Us,
                })
            }
            Some("HK") => {
                let digits = body.trim_start_matches('0');
                let valid = !body.is_empty()
                    && body.len() <= 5
                    && body.bytes().all(|byte| byte.is_ascii_digit())
                    && digits.len() <= 4;
                if !valid {
                    return Err(malformed());
                }
                Ok(Self {
                    code: format!("{digits:0>4}.HK"),
                    market: Market::HongKong,
                })
            }
            Some("SI") => {
                let valid = (1..=5).contains(&body.len())
                    && body.bytes().all(|byte| byte.is_ascii_alphanumeric());
                if !valid {
                    return Err(malformed());
                }
                Ok(Self {
                    code: format!("{body}.SI"),
                    market: Market::Singapore,
                })
            }
            Some("SS" | "SZ" | "BJ") => Err(SymbolError::UnsupportedMarket(input.to_owned())),
            Some(_) => Err(malformed()),
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn market(&self) -> Market {
        self.market
    }

    /// 交易币种。
    pub fn trading_currency(&self) -> crate::Fiat {
        match self.market {
            Market::Us => crate::Fiat::Usd,
            Market::HongKong => crate::Fiat::Hkd,
            Market::Singapore => crate::Fiat::Sgd,
        }
    }
}

/// 1 到 5 个字母，可带一个类别后缀（`BRK-B`）。
fn is_us_ticker(text: &str) -> bool {
    let (root, class) = match text.split_once('-') {
        Some((root, class)) => (root, Some(class)),
        None => (text, None),
    };
    let root_ok =
        (1..=5).contains(&root.len()) && root.bytes().all(|byte| byte.is_ascii_uppercase());
    let class_ok = class.is_none_or(|class| {
        class.len() == 1 && class.bytes().all(|byte| byte.is_ascii_uppercase())
    });
    root_ok && class_ok
}

impl fmt::Display for Symbol {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.code)
    }
}

impl Serialize for Symbol {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.code)
    }
}

impl<'de> Deserialize<'de> for Symbol {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(input: &str) -> String {
        Symbol::parse(input).unwrap().code().to_owned()
    }

    #[test]
    fn normalizes_supported_markets() {
        assert_eq!(code("aapl"), "AAPL");
        assert_eq!(code(" BRK-B "), "BRK-B");
        assert_eq!(code("700.hk"), "0700.HK");
        assert_eq!(code("00700.HK"), "0700.HK");
        assert_eq!(code("9988.HK"), "9988.HK");
        assert_eq!(code("d05.si"), "D05.SI");
        assert_eq!(code("5E2.SI"), "5E2.SI");
    }

    #[test]
    fn reports_market_and_currency() {
        let symbol = Symbol::parse("0700.HK").unwrap();
        assert_eq!(symbol.market(), Market::HongKong);
        assert_eq!(symbol.trading_currency(), crate::Fiat::Hkd);
    }

    #[test]
    fn rejects_unsupported_markets() {
        for text in ["600519.SS", "000001.SZ", "430047.BJ"] {
            assert!(matches!(
                Symbol::parse(text),
                Err(SymbolError::UnsupportedMarket(_))
            ));
        }
    }

    #[test]
    fn rejects_malformed_codes() {
        for text in [
            "", "  ", "TOOLONGX", "BRK.B", "12345.HK", "AAPL1", "A-BC", "D05.XX",
        ] {
            assert!(Symbol::parse(text).is_err(), "{text} should be rejected");
        }
    }
}
