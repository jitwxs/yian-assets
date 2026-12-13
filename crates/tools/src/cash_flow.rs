//! Scheduled cash movements derived from the tools, independent of the ledger.
use chrono::{Days, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;

use crate::{Collection, Liability, TermDue};

/// What produced a movement, so the interface can open it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CashSource {
    Liability(i64),
    Subscription(i64),
    /// A term deposit, by its key on the assets page.
    Term(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CashKind {
    CardBill,
    Recurring,
    Loan,
    Subscription,
    Term,
}

pub struct CashMovement {
    date: NaiveDate,
    name: String,
    currency: Fiat,
    amount: Option<Decimal>,
    source: CashSource,
    kind: CashKind,
    overdue: bool,
}

impl CashMovement {
    pub fn date(&self) -> NaiveDate {
        self.date
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn currency(&self) -> Fiat {
        self.currency
    }
    /// Positive for inflows, negative for outflows, absent for unknown card bills.
    pub fn amount(&self) -> Option<Decimal> {
        self.amount
    }
    pub fn source(&self) -> &CashSource {
        &self.source
    }
    pub fn kind(&self) -> CashKind {
        self.kind
    }
    /// Was due before today and is assumed payable today.
    pub fn overdue(&self) -> bool {
        self.overdue
    }
}

/// Includes today and the following `days - 1` days. Overdue unpaid card bills and
/// recurring are assumed payable today. Term deposits are supplied only when released to cash.
pub fn cash_movements(
    data: &Collection,
    terms: &[TermDue],
    today: NaiveDate,
    days: u32,
) -> Vec<CashMovement> {
    let end = today
        .checked_add_days(Days::new(u64::from(days.max(1)) - 1))
        .unwrap_or(NaiveDate::MAX);
    let mut result = Vec::new();
    // An overdue item arrives here already moved to today.
    let mut add =
        |date: NaiveDate, overdue: bool, name: &str, currency, amount, source: CashSource, kind| {
            if (today..=end).contains(&date) {
                result.push(CashMovement {
                    date,
                    name: name.to_owned(),
                    currency,
                    amount,
                    source,
                    kind,
                    overdue,
                });
            }
        };
    for stored in &data.liabilities {
        let liability = &stored.value;
        let name = liability.name();
        let currency = liability.currency();
        let source = || CashSource::Liability(stored.id);
        match liability {
            Liability::CreditCard(card) => {
                for due in liability.dues(today).into_iter().filter(|due| !due.settled) {
                    add(
                        due.date.max(today),
                        due.date < today,
                        name,
                        currency,
                        due.amount.map(|amount| -amount),
                        source(),
                        CashKind::CardBill,
                    );
                }
                let mut statement = card.next_statement(card.next_statement(today));
                while card.due_of(statement) <= end {
                    // Recorded statements have already been handled by dues().
                    if card.bill_for(statement).is_none() {
                        add(
                            card.due_of(statement),
                            false,
                            name,
                            currency,
                            None,
                            source(),
                            CashKind::CardBill,
                        );
                    }
                    statement = card.next_statement(statement);
                }
            }
            Liability::Recurring(recurring) => {
                for due in liability
                    .dues(today)
                    .into_iter()
                    .filter(|due| !due.settled && due.date < today)
                {
                    add(
                        today,
                        true,
                        name,
                        currency,
                        due.amount.map(|amount| -amount),
                        source(),
                        CashKind::Recurring,
                    );
                }
                let Some(first) = recurring.next_period(today) else {
                    continue;
                };
                for index in first..5_000 {
                    let date = recurring.pay_date(index);
                    if date > end || recurring.end.is_some_and(|end| date > end) {
                        break;
                    }
                    if !recurring.is_paid(index, today) {
                        add(
                            date.max(today),
                            date < today,
                            name,
                            currency,
                            Some(-recurring.amount),
                            source(),
                            CashKind::Recurring,
                        );
                    }
                }
            }
            Liability::Loan(loan) => {
                for installment in loan.schedule() {
                    add(
                        installment.date,
                        false,
                        name,
                        currency,
                        Some(-installment.payment),
                        source(),
                        CashKind::Loan,
                    );
                }
            }
        }
    }
    for stored in &data.subscriptions {
        let subscription = &stored.value;
        if subscription.next_charge(today).is_none() {
            continue;
        }
        let card = data
            .liabilities
            .iter()
            .find_map(|stored| match &stored.value {
                Liability::CreditCard(card) if Some(stored.id) == subscription.payment => {
                    Some(card)
                }
                _ => None,
            });
        for charge in (0..5_000)
            .map(|index| subscription.charge_date(index))
            .skip_while(|date| *date < today)
            .take_while(|date| *date <= end)
        {
            let date = if let Some(card) = card {
                let latest = card.latest_statement(charge);
                let statement = if latest == charge {
                    latest
                } else {
                    card.next_statement(charge)
                };
                // The recorded statement already represents its full cash outflow.
                if card
                    .bill_for(statement)
                    .is_some_and(|bill| bill.amount.is_some() || card.is_settled(bill, today))
                {
                    continue;
                }
                card.due_of(statement)
            } else {
                charge
            };
            add(
                date,
                false,
                &subscription.name,
                subscription.currency,
                Some(-subscription.amount),
                CashSource::Subscription(stored.id),
                CashKind::Subscription,
            );
        }
    }
    for term in terms {
        add(
            term.maturity,
            false,
            &term.name,
            term.currency,
            Some(term.amount),
            CashSource::Term(term.key.clone()),
            CashKind::Term,
        );
    }
    // Outflows before inflows on the same day, so the lowest balance is not hidden.
    result.sort_by_key(|movement| (movement.date, movement.kind == CashKind::Term));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bill, CreditCard, Cycle, DueRule, Platform, Stored, Subscription};

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn card_subscription_uses_payment_date_and_is_not_added_to_recorded_bill() {
        let mut data = Collection::default();
        data.liabilities.push(Stored {
            id: 1,
            value: Liability::CreditCard(CreditCard {
                name: "Card".into(),
                last4: None,
                currency: Fiat::Cny,
                limit: Decimal::from(1000),
                statement_day: 10,
                due: DueRule::FixedDay(25),
                auto_pay: false,
                bills: vec![Bill {
                    statement: date(2026, 1, 10),
                    amount: Some(Decimal::from(42)),
                    minimum: None,
                    paid: None,
                }],
                note: None,
            }),
        });
        data.subscriptions.push(Stored {
            id: 2,
            value: Subscription {
                name: "Subscription".into(),
                platform: Platform::AppStore,
                amount: Decimal::from(10),
                currency: Fiat::Cny,
                cycle: Cycle::Monthly,
                first_charge: date(2026, 1, 5),
                auto_renew: true,
                ended: None,
                payment: Some(1),
                note: None,
            },
        });
        let flows = cash_movements(&data, &[], date(2026, 1, 1), 90);
        let known: Vec<_> = flows
            .iter()
            .filter_map(|flow| Some((flow.date(), flow.amount()?)))
            .collect();
        assert_eq!(
            known,
            vec![
                (date(2026, 1, 25), Decimal::from(-42)),
                (date(2026, 2, 25), Decimal::from(-10)),
                (date(2026, 3, 25), Decimal::from(-10)),
            ]
        );
        assert!(
            flows
                .iter()
                .any(|flow| flow.date() == date(2026, 3, 25) && flow.amount().is_none())
        );
    }

    fn card(bill: NaiveDate, amount: i64) -> Collection {
        let mut data = Collection::default();
        data.liabilities.push(Stored {
            id: 7,
            value: Liability::CreditCard(CreditCard {
                name: "Card".into(),
                last4: None,
                currency: Fiat::Cny,
                limit: Decimal::from(1000),
                statement_day: 10,
                due: DueRule::FixedDay(25),
                auto_pay: false,
                bills: vec![Bill {
                    statement: bill,
                    amount: Some(Decimal::from(amount)),
                    minimum: None,
                    paid: None,
                }],
                note: None,
            }),
        });
        data
    }

    #[test]
    fn an_overdue_bill_is_moved_to_today_and_keeps_its_source() {
        let data = card(date(2026, 1, 10), 300);
        let flows = cash_movements(&data, &[], date(2026, 2, 1), 30);
        let first = &flows[0];
        assert_eq!(first.date(), date(2026, 2, 1));
        assert!(first.overdue());
        assert_eq!(first.amount(), Some(Decimal::from(-300)));
        assert_eq!(first.source(), &CashSource::Liability(7));
        assert_eq!(first.kind(), CashKind::CardBill);
    }

    #[test]
    fn the_horizon_bounds_the_movements() {
        let data = card(date(2026, 1, 10), 300);
        let today = date(2026, 1, 1);
        let last = |days| {
            cash_movements(&data, &[], today, days)
                .last()
                .map(CashMovement::date)
        };
        assert_eq!(last(30), Some(date(2026, 1, 25)));
        assert_eq!(last(365), Some(date(2026, 12, 25)));
        let term = TermDue {
            key: "Bank:term:1".into(),
            name: "Deposit".into(),
            amount: Decimal::from(500),
            currency: Fiat::Cny,
            maturity: date(2026, 1, 25),
        };
        let flows = cash_movements(&data, std::slice::from_ref(&term), today, 30);
        let same_day: Vec<_> = flows
            .iter()
            .filter(|flow| flow.date() == date(2026, 1, 25))
            .map(CashMovement::kind)
            .collect();
        assert_eq!(same_day, [CashKind::CardBill, CashKind::Term]);
    }
}
