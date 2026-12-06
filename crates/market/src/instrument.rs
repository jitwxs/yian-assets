use ledger::{Crypto, Fiat, Holding, Symbol};

/// 估值要用到的价格来源。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Instrument {
    Stock(Symbol),
    /// 一单位该法币值多少人民币。
    FiatInCny(Fiat),
    /// 一单位该加密货币值多少美元。
    CryptoInUsd(Crypto),
    /// 黄金，美元每盎司（COMEX 期货）。
    GoldInUsd,
}

impl Instrument {
    /// Yahoo Finance 的代码。不需要行情的（人民币本身、固定 1 美元的 USDG）返回 `None`。
    pub fn yahoo_symbol(&self) -> Option<String> {
        match self {
            Self::Stock(symbol) => Some(symbol.code().to_owned()),
            Self::FiatInCny(Fiat::Cny) => None,
            Self::FiatInCny(fiat) => Some(format!("{}CNY=X", fiat.code())),
            Self::CryptoInUsd(Crypto::Usdg) => None,
            Self::CryptoInUsd(asset) => Some(format!("{}-USD", asset.code())),
            Self::GoldInUsd => Some("GC=F".to_owned()),
        }
    }
}

/// 给一项持仓估值需要哪些价格。
pub fn instruments_for(holding: &Holding) -> Vec<Instrument> {
    let usd = Instrument::FiatInCny(Fiat::Usd);
    match holding {
        Holding::Fiat(balance) => vec![Instrument::FiatInCny(balance.currency())],
        Holding::TermDeposit(deposit) => vec![Instrument::FiatInCny(deposit.currency())],
        Holding::Crypto(balance) => {
            let mut instruments = vec![Instrument::CryptoInUsd(balance.asset()), usd];
            if let Some(currency) = balance
                .cost_currency()
                .filter(|&currency| currency != Fiat::Usd)
            {
                instruments.push(Instrument::FiatInCny(currency));
            }
            instruments
        }
        Holding::Gold(_) | Holding::GoldBar(_) => vec![Instrument::GoldInUsd, usd],
        // 基金净值由用户录入，不需要行情。
        Holding::Fund(_) => Vec::new(),
        Holding::Stock(stock) => vec![
            Instrument::Stock(stock.symbol().clone()),
            Instrument::FiatInCny(stock.symbol().trading_currency()),
            // 没有行情时按成本估值，需要成本币种的汇率。
            Instrument::FiatInCny(stock.cost_currency()),
        ],
    }
}
