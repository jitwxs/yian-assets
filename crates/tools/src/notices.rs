//! 通知：由定期存单和各工具的到期事项派生，落库后只增不删。
//!
//! 这里是纯逻辑：给出当前全部来源，算出需要写入的记录；存取由调用方负责。

use rust_i18n::t;
use std::collections::HashSet;

use chrono::{Duration, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;

use crate::{Collection, DueKind, ItemStatus, Liability, SubscriptionState, items::Item};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeKind {
    Term,
    CardDue,
    RentDue,
    LoanDue,
    SubRenewal,
    SubExpiry,
    LeaseEnd,
    Warranty,
    PlanDeadline,
}

impl NoticeKind {
    pub const ALL: [NoticeKind; 9] = [
        Self::Term,
        Self::CardDue,
        Self::RentDue,
        Self::LoanDue,
        Self::SubRenewal,
        Self::SubExpiry,
        Self::LeaseEnd,
        Self::Warranty,
        Self::PlanDeadline,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Term => "term",
            Self::CardDue => "card_due",
            Self::RentDue => "rent_due",
            Self::LoanDue => "loan_due",
            Self::SubRenewal => "sub_renewal",
            Self::SubExpiry => "sub_expiry",
            Self::LeaseEnd => "lease_end",
            Self::Warranty => "warranty",
            Self::PlanDeadline => "plan_deadline",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    /// 到期前多少天开始提醒。
    pub fn lead_days(self) -> i64 {
        match self {
            Self::CardDue | Self::RentDue | Self::LoanDue | Self::SubRenewal => 3,
            Self::SubExpiry | Self::PlanDeadline => 7,
            Self::Term | Self::LeaseEnd | Self::Warranty => 30,
        }
    }
}

/// 一条落库的通知。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// `{kind}:{source}:{due}`
    pub key: String,
    pub kind: NoticeKind,
    /// 来源：`term:{键}`、`liability:{id}`、`subscription:{id}`、`item:{id}`、`plan:{id}`。
    pub source: String,
    pub title: String,
    pub amount: Option<Decimal>,
    pub currency: Option<Fiat>,
    pub due: NaiveDate,
    /// 首次出现的日期。
    pub created: NaiveDate,
    /// 处理日期：已还、已付、计划达成。
    pub resolved: Option<NaiveDate>,
    /// 来源已被删除。
    pub orphaned: bool,
}

impl Notice {
    /// 灰显：已过到期日、已处理或来源已删除。
    pub fn greyed(&self, today: NaiveDate) -> bool {
        self.due < today || self.resolved.is_some() || self.orphaned
    }

    /// 计入角标：到期日当天仍计数。
    pub fn counts(&self, today: NaiveDate) -> bool {
        !self.greyed(today)
    }
}

pub fn unresolved_count(notices: &[Notice], today: NaiveDate) -> usize {
    notices.iter().filter(|notice| notice.counts(today)).count()
}

/// 某一刻某个来源的一件到期事项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub kind: NoticeKind,
    pub source: String,
    pub title: String,
    pub amount: Option<Decimal>,
    pub currency: Option<Fiat>,
    pub due: NaiveDate,
    pub resolved: bool,
}

impl Candidate {
    fn key(&self) -> String {
        format!("{}:{}:{}", self.kind.code(), self.source, self.due)
    }

    /// 已进入提醒窗口，且不是太久以前的。
    fn in_window(&self, today: NaiveDate) -> bool {
        today >= self.due - Duration::days(self.kind.lead_days())
            && self.due >= today - Duration::days(60)
    }
}

/// 账本最新一期里的一张定期存单。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermDue {
    /// 资产页里稳定的键。
    pub key: String,
    pub name: String,
    pub amount: Decimal,
    pub currency: Fiat,
    pub maturity: NaiveDate,
}

fn item_source(id: i64) -> String {
    format!("item:{id}")
}

/// 所有来源的稳定标识，用来判断一条通知的来源是否还在。
pub fn sources(collection: &Collection, terms: &[TermDue]) -> HashSet<String> {
    terms
        .iter()
        .map(|term| format!("term:{}", term.key))
        .chain(collection.plans.iter().map(|s| format!("plan:{}", s.id)))
        .chain(collection.items.iter().map(|s| item_source(s.id)))
        .chain(
            collection
                .subscriptions
                .iter()
                .map(|s| format!("subscription:{}", s.id)),
        )
        .chain(
            collection
                .liabilities
                .iter()
                .map(|s| format!("liability:{}", s.id)),
        )
        .collect()
}

/// 当前所有来源的到期事项。`achieved` 是已达成的攒钱计划 id。
pub fn candidates(
    collection: &Collection,
    terms: &[TermDue],
    achieved: &[i64],
    today: NaiveDate,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for term in terms {
        out.push(Candidate {
            kind: NoticeKind::Term,
            source: format!("term:{}", term.key),
            title: t!("notice.title.term", name = term.name).into_owned(),
            amount: Some(term.amount),
            currency: Some(term.currency),
            due: term.maturity,
            resolved: false,
        });
    }
    for stored in &collection.liabilities {
        let source = format!("liability:{}", stored.id);
        for due in stored.value.dues(today) {
            let (kind, suffix) = match due.kind {
                DueKind::Card => (NoticeKind::CardDue, "notice.title.card"),
                DueKind::Recurring => (NoticeKind::RentDue, "notice.title.rent"),
                DueKind::Loan => (NoticeKind::LoanDue, "notice.title.loan"),
            };
            out.push(Candidate {
                kind,
                source: source.clone(),
                title: t!(suffix, name = stored.value.name()).into_owned(),
                amount: due.amount,
                currency: Some(due.currency),
                due: due.date,
                resolved: due.settled,
            });
        }
        if let Liability::Recurring(recurring) = &stored.value
            && let Some(end) = recurring.end
        {
            out.push(Candidate {
                kind: NoticeKind::LeaseEnd,
                source,
                title: t!("notice.title.lease_end", name = recurring.name).into_owned(),
                amount: None,
                currency: None,
                due: end,
                resolved: false,
            });
        }
    }
    for stored in &collection.subscriptions {
        let subscription = &stored.value;
        let source = format!("subscription:{}", stored.id);
        match subscription.state(today) {
            SubscriptionState::Renewing => {
                if let Some(date) = subscription.next_charge(today) {
                    out.push(Candidate {
                        kind: NoticeKind::SubRenewal,
                        source,
                        title: t!("notice.title.renewal", name = subscription.name).into_owned(),
                        amount: Some(subscription.amount),
                        currency: Some(subscription.currency),
                        due: date,
                        resolved: false,
                    });
                }
            }
            SubscriptionState::Ending(ended) => out.push(Candidate {
                kind: NoticeKind::SubExpiry,
                source,
                title: t!("notice.title.sub_expiry", name = subscription.name).into_owned(),
                amount: None,
                currency: None,
                due: ended,
                resolved: false,
            }),
            SubscriptionState::Ended => {}
        }
    }
    for stored in &collection.items {
        let item: &Item = &stored.value;
        if let Some(until) = item.warranty_until
            && matches!(item.status, ItemStatus::InUse | ItemStatus::Idle)
        {
            out.push(Candidate {
                kind: NoticeKind::Warranty,
                source: item_source(stored.id),
                title: t!("notice.title.warranty", name = item.name).into_owned(),
                amount: None,
                currency: None,
                due: until,
                resolved: false,
            });
        }
    }
    for stored in &collection.plans {
        let plan = &stored.value;
        out.push(Candidate {
            kind: NoticeKind::PlanDeadline,
            source: format!("plan:{}", stored.id),
            title: t!("notice.title.plan", name = plan.name).into_owned(),
            amount: None,
            currency: None,
            due: plan.end,
            resolved: achieved.contains(&stored.id),
        });
    }
    out
}

/// 需要写入的记录（新增或变化的）。永远不删除。
pub fn sync(
    existing: &[Notice],
    candidates: &[Candidate],
    alive: &HashSet<String>,
    today: NaiveDate,
) -> Vec<Notice> {
    let mut changed = Vec::new();
    let mut seen = HashSet::new();
    for candidate in candidates {
        let key = candidate.key();
        if !seen.insert(key.clone()) {
            continue;
        }
        match existing.iter().find(|notice| notice.key == key) {
            Some(current) => {
                let mut next = current.clone();
                next.title = candidate.title.clone();
                next.amount = candidate.amount;
                next.currency = candidate.currency;
                next.orphaned = false;
                next.resolved = if candidate.resolved {
                    current.resolved.or(Some(today))
                } else {
                    None
                };
                if next != *current {
                    changed.push(next);
                }
            }
            None if candidate.in_window(today) => changed.push(Notice {
                key,
                kind: candidate.kind,
                source: candidate.source.clone(),
                title: candidate.title.clone(),
                amount: candidate.amount,
                currency: candidate.currency,
                due: candidate.due,
                created: today,
                resolved: candidate.resolved.then_some(today),
                orphaned: false,
            }),
            None => {}
        }
    }
    for notice in existing {
        if seen.contains(&notice.key) {
            continue;
        }
        if !alive.contains(&notice.source) {
            if !notice.orphaned {
                let mut next = notice.clone();
                next.orphaned = true;
                changed.push(next);
            }
        } else if notice.resolved.is_none() && notice.due >= today {
            // 来源还在，但这件事不再出现（例如改了还款日、关闭了续费）：视为已处理。
            let mut next = notice.clone();
            next.resolved = Some(today);
            changed.push(next);
        }
    }
    changed
}

/// 合并一次同步的结果。
pub fn apply(existing: &mut Vec<Notice>, changed: Vec<Notice>) {
    for notice in changed {
        match existing
            .iter_mut()
            .find(|current| current.key == notice.key)
        {
            Some(current) => *current = notice,
            None => existing.push(notice),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cycle, DueRule, Platform, Stored, Subscription, liabilities::CreditCard};

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn collection() -> Collection {
        let card = CreditCard {
            name: "招行".into(),
            last4: None,
            currency: Fiat::Cny,
            limit: "50000".parse().unwrap(),
            statement_day: 12,
            due: DueRule::FixedDay(8),
            auto_pay: false,
            bills: vec![crate::Bill {
                statement: day("2026-11-12"),
                amount: Some("6320".parse().unwrap()),
                minimum: None,
                paid: None,
            }],
            note: None,
        };
        let subscription = Subscription {
            name: "iCloud+".into(),
            platform: Platform::AppStore,
            amount: "21".parse().unwrap(),
            currency: Fiat::Cny,
            cycle: Cycle::Monthly,
            first_charge: day("2026-01-08"),
            auto_renew: true,
            ended: None,
            payment: None,
            note: None,
        };
        Collection {
            subscriptions: vec![Stored {
                id: 7,
                value: subscription,
            }],
            liabilities: vec![Stored {
                id: 3,
                value: Liability::CreditCard(card),
            }],
            ..Default::default()
        }
    }

    fn run(existing: &mut Vec<Notice>, collection: &Collection, today: &str) -> Vec<Notice> {
        let today = day(today);
        let found = candidates(collection, &[], &[], today);
        let changed = sync(existing, &found, &sources(collection, &[]), today);
        apply(existing, changed.clone());
        changed
    }

    #[test]
    fn entering_the_window_inserts_once() {
        let collection = collection();
        let mut notices = Vec::new();
        // 12-04：离 12-08 还有 4 天，还没进入 3 天窗口。
        let first = run(&mut notices, &collection, "2026-12-04");
        assert!(first.iter().all(|n| n.kind != NoticeKind::SubRenewal));
        let second = run(&mut notices, &collection, "2026-12-05");
        let renewal: Vec<_> = second
            .iter()
            .filter(|n| n.kind == NoticeKind::SubRenewal)
            .collect();
        assert_eq!(renewal.len(), 1);
        assert_eq!(renewal[0].key, "sub_renewal:subscription:7:2026-12-08");
        assert_eq!(renewal[0].created, day("2026-12-05"));
        // 重复同步不产生新记录。
        assert!(run(&mut notices, &collection, "2026-12-05").is_empty());
    }

    #[test]
    fn counting_includes_the_due_day_and_excludes_the_next() {
        let collection = collection();
        let mut notices = Vec::new();
        run(&mut notices, &collection, "2026-12-05");
        let renewal = |today: &str| {
            notices
                .iter()
                .filter(|n| n.kind == NoticeKind::SubRenewal && n.counts(day(today)))
                .count()
        };
        assert_eq!(renewal("2026-12-08"), 1);
        assert_eq!(renewal("2026-12-09"), 0);
        // 过期后记录仍在。
        assert!(notices.iter().any(|n| n.kind == NoticeKind::SubRenewal));
    }

    #[test]
    fn settling_a_bill_resolves_its_notice() {
        let mut collection = collection();
        let mut notices = Vec::new();
        run(&mut notices, &collection, "2026-12-06");
        let due = notices
            .iter()
            .find(|n| n.kind == NoticeKind::CardDue && n.due == day("2026-12-08"))
            .unwrap();
        assert!(due.counts(day("2026-12-06")));
        assert_eq!(unresolved_count(&notices, day("2026-12-06")), 2);

        let Liability::CreditCard(card) = &mut collection.liabilities[0].value else {
            unreachable!()
        };
        assert!(card.mark_paid(day("2026-12-06")));
        run(&mut notices, &collection, "2026-12-06");
        let due = notices
            .iter()
            .find(|n| n.kind == NoticeKind::CardDue && n.due == day("2026-12-08"))
            .unwrap();
        assert_eq!(due.resolved, Some(day("2026-12-06")));
        assert!(!due.counts(day("2026-12-06")));
        assert_eq!(unresolved_count(&notices, day("2026-12-06")), 1);
    }

    #[test]
    fn deleted_sources_are_orphaned_not_removed() {
        let mut collection = collection();
        let mut notices = Vec::new();
        run(&mut notices, &collection, "2026-12-06");
        let before = notices.len();
        collection.subscriptions.clear();
        run(&mut notices, &collection, "2026-12-06");
        assert_eq!(notices.len(), before);
        let orphan = notices
            .iter()
            .find(|n| n.kind == NoticeKind::SubRenewal)
            .unwrap();
        assert!(orphan.orphaned && orphan.greyed(day("2026-12-06")));
        assert!(!orphan.counts(day("2026-12-06")));
    }

    #[test]
    fn ending_a_subscription_resolves_its_renewal_and_adds_an_expiry_later() {
        let mut collection = collection();
        let mut notices = Vec::new();
        run(&mut notices, &collection, "2026-12-06");
        collection.subscriptions[0].value.end_on(day("2027-02-01"));
        run(&mut notices, &collection, "2026-12-06");
        let renewal = notices
            .iter()
            .find(|n| n.kind == NoticeKind::SubRenewal)
            .unwrap();
        assert!(renewal.resolved.is_some());
        // 到期日在 7 天窗口之外，临近时才出现。
        assert!(notices.iter().all(|n| n.kind != NoticeKind::SubExpiry));
        run(&mut notices, &collection, "2027-01-26");
        assert!(
            notices
                .iter()
                .any(|n| n.kind == NoticeKind::SubExpiry && n.due == day("2027-02-01"))
        );
    }

    #[test]
    fn terms_notify_thirty_days_ahead() {
        let collection = Collection::default();
        let term = TermDue {
            key: "deposit-1".into(),
            name: "一年期定存".into(),
            amount: "30000".parse().unwrap(),
            currency: Fiat::Cny,
            maturity: day("2026-12-20"),
        };
        let today = day("2026-11-20");
        let found = candidates(&collection, std::slice::from_ref(&term), &[], today);
        let alive = sources(&collection, std::slice::from_ref(&term));
        assert_eq!(sync(&[], &found, &alive, today).len(), 1);
        let early = day("2026-11-19");
        let found = candidates(&collection, std::slice::from_ref(&term), &[], early);
        assert!(sync(&[], &found, &alive, early).is_empty());
    }

    #[test]
    fn ancient_events_are_not_backfilled() {
        let collection = Collection::default();
        let term = TermDue {
            key: "old".into(),
            name: "旧存单".into(),
            amount: "1".parse().unwrap(),
            currency: Fiat::Cny,
            maturity: day("2026-01-01"),
        };
        let today = day("2026-12-05");
        let found = candidates(&collection, std::slice::from_ref(&term), &[], today);
        assert!(
            sync(
                &[],
                &found,
                &sources(&collection, std::slice::from_ref(&term)),
                today
            )
            .is_empty()
        );
    }
}
