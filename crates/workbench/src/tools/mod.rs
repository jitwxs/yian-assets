//! 工具：攒钱、物品、订阅、负债、礼金、现金流六个页面，和它们产生的到期通知。

use rust_i18n::t;
use std::collections::HashSet;

use chrono::{Local, NaiveDate};
use ledger::Fiat;
use market::PriceBook;
use rust_decimal::Decimal;
use tools::{Plan, TermDue};
use valuation::Basis;

use crate::navigation::Destination;
use crate::notices_model::NoticesModel;
use crate::shell::Shell;
use crate::tools_model::ToolsModel;

mod cash_flow;
pub(crate) mod common;
mod gifts;
mod items;
mod liabilities;
pub(crate) mod notifications;
mod savings;
mod subscriptions;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, Subscription, Window};

/// 通知点击后要定位到的对象。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// 资产页里的一张定期存单，键同资产页的行键。
    Term(String),
    Plan(i64),
    Item(i64),
    Subscription(i64),
    Liability(i64),
}

impl Target {
    /// 通知的来源标识（`term:…`、`plan:…`）还原成定位目标。
    pub fn from_source(source: &str) -> Option<Self> {
        let (kind, rest) = source.split_once(':')?;
        match kind {
            "term" => Some(Self::Term(rest.to_owned())),
            "plan" => rest.parse().ok().map(Self::Plan),
            "item" => rest.parse().ok().map(Self::Item),
            "subscription" => rest.parse().ok().map(Self::Subscription),
            "liability" => rest.parse().ok().map(Self::Liability),
            _ => None,
        }
    }
}

/// 工具页面的界面状态。
pub(crate) struct ToolsState {
    /// 当前展开的行，每页至多一行。
    pub expanded: Option<(Destination, i64)>,
    /// 通知跳转后要滚到的行。
    pub highlight: Option<(Destination, i64)>,
    pub savings_filter: savings::Filter,
    pub items_filter: items::Filter,
    pub subscriptions_view: subscriptions::View,
    pub liabilities_filter: liabilities::Filter,
    pub cash_flow: cash_flow::View,
    pub gifts_view: gifts::View,
    pub bell_open: bool,
    pub items_search: Entity<InputState>,
    pub subscriptions_search: Entity<InputState>,
    pub gifts_search: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl ToolsState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let items_search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("items.search")));
        let subscriptions_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("subscriptions.search")));
        let gifts_search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("gifts.search")));
        let subscriptions = [&items_search, &subscriptions_search, &gifts_search]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect();
        Self {
            expanded: None,
            highlight: None,
            savings_filter: savings::Filter::default(),
            items_filter: items::Filter::default(),
            subscriptions_view: subscriptions::View::default(),
            liabilities_filter: liabilities::Filter::default(),
            cash_flow: cash_flow::View::default(),
            gifts_view: gifts::View::default(),
            bell_open: false,
            items_search,
            subscriptions_search,
            gifts_search,
            _subscriptions: subscriptions,
        }
    }
}

pub(crate) fn today() -> NaiveDate {
    Local::now().date_naive()
}

/// 某个计划的进度曲线：每期快照里，计划范围内的资产折成计划币种的价值。
pub(crate) fn plan_series(
    ledger: &ledger::Ledger,
    book: &PriceBook,
    plan: &Plan,
) -> Vec<(NaiveDate, Decimal)> {
    ledger
        .snapshots()
        .iter()
        .map(|snapshot| {
            let values =
                valuation::value_snapshot(snapshot, book, plan.currency, Basis::SnapshotDate);
            let value = match &plan.scope {
                tools::Scope::NetWorth => values.net_worth(),
                tools::Scope::Accounts(names) => {
                    names.iter().map(|name| values.account_value(name)).sum()
                }
            };
            (snapshot.date(), value)
        })
        .collect()
}

/// 折成 `to` 币种的换算，按今天的汇率。
pub(crate) fn converter(
    book: &PriceBook,
    today: NaiveDate,
    to: Fiat,
) -> impl Fn(Decimal, Fiat) -> Option<Decimal> + '_ {
    move |amount, from| valuation::convert(book, today, Basis::Latest, amount, from, to)
}

impl Shell {
    pub(crate) fn tools_data(&self, cx: &gpui_kit::App) -> tools::Collection {
        ToolsModel::global(cx).read(cx).snapshot()
    }

    /// 账本最新一期里的定期存单。
    pub(crate) fn term_dues(&self, cx: &gpui_kit::App) -> Vec<TermDue> {
        let model = self.ledger.read(cx);
        let Some(snapshot) = model.ledger().latest() else {
            return Vec::new();
        };
        crate::assets::term_dues(snapshot)
    }

    /// 账本进入或退出演示时，工具数据跟着换。
    pub(crate) fn sync_tools_demo(&mut self, cx: &mut Context<Self>) {
        let model = self.ledger.read(cx);
        let demo = (model.source() == crate::ledger_model::DataSource::Demo).then(|| {
            let accounts: Vec<&str> = model
                .ledger()
                .accounts()
                .iter()
                .map(|account| account.name())
                .collect();
            tools::demo::collection(today(), &accounts)
        });
        ToolsModel::global(cx).update(cx, |tools, cx| tools.sync_demo(demo, cx));
    }

    /// 把当前所有来源的到期事项同步成通知。
    pub(crate) fn sync_notices(&mut self, cx: &mut Context<Self>) {
        let today = today();
        let data = self.tools_data(cx);
        let terms = self.term_dues(cx);
        let achieved = self.achieved_plans(&data, cx);
        let candidates = tools::candidates(&data, &terms, &achieved, today);
        let alive: HashSet<String> = tools::sources(&data, &terms);
        NoticesModel::global(cx).update(cx, |model, cx| model.sync(&candidates, &alive, today, cx));
    }

    pub(crate) fn achieved_plans(&self, data: &tools::Collection, cx: &gpui_kit::App) -> Vec<i64> {
        let today = today();
        let model = self.ledger.read(cx);
        let book = self.market.read(cx).book();
        data.plans
            .iter()
            .filter(|stored| {
                let series = plan_series(model.ledger(), book, &stored.value);
                stored
                    .value
                    .progress(&series, today)
                    .is_some_and(|progress| progress.status == tools::PlanStatus::Achieved)
            })
            .map(|stored| stored.id)
            .collect()
    }

    /// 跳到某个对象：切到对应页面，展开那一行。
    pub fn reveal(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Term(key) => {
                self.navigate(Destination::Assets, window, cx);
                self.reveal_term(key, cx);
            }
            Target::Plan(id) => self.reveal_row(Destination::Savings, id, window, cx),
            Target::Item(id) => self.reveal_row(Destination::Items, id, window, cx),
            Target::Subscription(id) => self.reveal_row(Destination::Subscriptions, id, window, cx),
            Target::Liability(id) => self.reveal_row(Destination::Liabilities, id, window, cx),
        }
    }

    fn reveal_row(
        &mut self,
        page: Destination,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(page, window, cx);
        self.tools.expanded = Some((page, id));
        self.tools.highlight = Some((page, id));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 演示数据里的攒钱计划，按演示账本算出来正好各是一种状态。
    #[test]
    fn demo_plans_cover_every_status() {
        let today = chrono::Local::now().date_naive();
        let ledger = ledger::demo::ledger_at(today);
        let accounts: Vec<&str> = ledger.accounts().iter().map(|a| a.name()).collect();
        let data = tools::demo::collection(today, &accounts);
        let book = PriceBook::default();
        let statuses: Vec<tools::PlanStatus> = data
            .plans
            .iter()
            .map(|stored| {
                let series = plan_series(&ledger, &book, &stored.value);
                stored.value.progress(&series, today).unwrap().status
            })
            .collect();
        use tools::PlanStatus::{Achieved, Active, Missed, NotStarted};
        assert_eq!(statuses, [Active, Active, NotStarted, Achieved, Missed]);
    }
}
