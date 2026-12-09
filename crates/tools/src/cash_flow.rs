//! Scheduled cash movements derived from the tools, independent of the ledger.
use chrono::{Days, NaiveDate};
use ledger::Fiat;
use rust_decimal::Decimal;

use crate::{Collection, Liability, TermDue};

pub struct CashMovement {
    date: NaiveDate,
    name: String,
    currency: Fiat,
    amount: Option<Decimal>,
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
}

/// Includes today and the following 89 days. Overdue unpaid card bills and rent
/// are assumed payable today. Term deposits are supplied only when released to cash.
pub fn cash_movements(data: &Collection, terms: &[TermDue], today: NaiveDate) -> Vec<CashMovement> {
    let end = today
        .checked_add_days(Days::new(89))
        .unwrap_or(NaiveDate::MAX);
    let mut result = Vec::new();
    let mut add = |date, name: &str, currency, amount| {
        if (today..=end).contains(&date) {
            result.push(CashMovement {
                date,
                name: name.to_owned(),
                currency,
                amount,
            });
        }
    };
    for stored in &data.liabilities {
        let liability = &stored.value;
        let name = liability.name();
        let currency = liability.currency();
        match liability {
            Liability::CreditCard(card) => {
                for due in liability.dues(today).into_iter().filter(|due| !due.settled) {
                    add(
                        due.date.max(today),
                        name,
                        currency,
                        due.amount.map(|amount| -amount),
                    );
                }
                let mut statement = card.next_statement(card.next_statement(today));
                while card.due_of(statement) <= end {
                    // Recorded statements have already been handled by dues().
                    if card.bill_for(statement).is_none() {
                        add(card.due_of(statement), name, currency, None);
                    }
                    statement = card.next_statement(statement);
                }
            }
            Liability::Rent(rent) => {
                for due in liability
                    .dues(today)
                    .into_iter()
                    .filter(|due| !due.settled && due.date < today)
                {
                    add(today, name, currency, due.amount.map(|amount| -amount));
                }
                let Some(first) = rent.next_period(today) else {
                    continue;
                };
                for index in first..5_000 {
                    let date = rent.pay_date(index);
                    if date > end || rent.lease_end.is_some_and(|end| date > end) {
                        break;
                    }
                    if !rent.is_paid(index, today) {
                        add(date.max(today), name, currency, Some(-rent.amount));
                    }
                }
            }
            Liability::Loan(loan) => {
                for installment in loan.schedule() {
                    add(installment.date, name, currency, Some(-installment.payment));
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
                &subscription.name,
                subscription.currency,
                Some(-subscription.amount),
            );
        }
    }
    for term in terms {
        add(term.maturity, &term.name, term.currency, Some(term.amount));
    }
    result.sort_by_key(CashMovement::date);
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
        let flows = cash_movements(&data, &[], date(2026, 1, 1));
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
}
