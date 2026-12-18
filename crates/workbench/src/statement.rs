//! 结单：把账本和四个工具里的全部数据整理成一份 PDF 报告。
//!
//! 这里只负责取数和格式化，排版和输出在 `statement` crate。结单是用户主动导出的文件，
//! 金额照实写出，不受隐私模式遮挡的影响。

use rust_i18n::t;
use std::borrow::Cow;

use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::Context;
use ledger::Fiat;
use rust_decimal::{Decimal, prelude::ToPrimitive as _};
use statement::{Bar, Block, Cell, Chart, Column, Metric, Section, Statement, Table, Tone};
use tools::{ItemStatus, NoticeKind, PlanStatus, RecurringState};
use valuation::{AssetClass, Basis, Dimension, Period};

use crate::format;
use crate::shell::Shell;
use crate::ui;

fn kind_label(kind: NoticeKind) -> Cow<'static, str> {
    match kind {
        NoticeKind::Term => t!("notice.term"),
        NoticeKind::CardDue => t!("notice.card_due"),
        NoticeKind::RecurringDue => t!("notice.recurring_due"),
        NoticeKind::LoanDue => t!("notice.loan_due"),
        NoticeKind::RecurringEnd => t!("notice.recurring_end"),
        NoticeKind::Warranty => t!("notice.warranty"),
        NoticeKind::PlanDeadline => t!("notice.plan_deadline"),
    }
}

fn tone(value: Decimal) -> Tone {
    if value.is_zero() {
        Tone::Neutral
    } else if value.is_sign_negative() {
        Tone::Fall
    } else {
        Tone::Rise
    }
}

fn signed_money(value: Decimal, currency: Fiat) -> String {
    let text = ui::money(value, currency, false);
    if value.is_sign_negative() || value.is_zero() {
        text
    } else {
        format!("+{text}")
    }
}

fn change_cell(delta: Decimal, percent: Option<Decimal>, currency: Fiat) -> Cell {
    let mut text = signed_money(delta, currency);
    if let Some(percent) = percent {
        text.push_str(&format!("  {}", format::percent(percent, true)));
    }
    Cell::toned(text, tone(delta))
}

fn date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn share(value: Decimal, total: Decimal) -> String {
    valuation::percent_of(value, total)
        .map_or_else(|| "—".to_owned(), |p| format::percent(p, false))
}

fn signed_percent(value: f64) -> String {
    if value < 0.0 {
        format!("{value:.2}%")
    } else {
        format!("+{value:.2}%")
    }
}

fn tone_f64(value: f64) -> Tone {
    if value > 0.0 {
        Tone::Rise
    } else if value < 0.0 {
        Tone::Fall
    } else {
        Tone::Neutral
    }
}

/// 收益与风险：组合一列，设了对比基准再加一列；下面一段说明最大回撤的区间。
fn risk_blocks(
    mine: &valuation::RiskStats,
    benchmark: Option<&(String, valuation::RiskStats)>,
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<Block> {
    let cells = |stats: &valuation::RiskStats| {
        vec![
            Cell::toned(
                signed_percent(stats.total_return),
                tone_f64(stats.total_return),
            ),
            stats.annualized_return.map_or_else(
                || Cell::toned(t!("pdf.risk.too_short"), Tone::Muted),
                |value| Cell::toned(signed_percent(value), tone_f64(value)),
            ),
            stats.volatility.map_or_else(
                || Cell::toned("—", Tone::Muted),
                |value| Cell::from(format!("{value:.2}%")),
            ),
            Cell::from(format::drawdown(stats.max_drawdown)),
            stats.sharpe.map_or_else(
                || Cell::toned("—", Tone::Muted),
                |value| Cell::from(format!("{value:.2}")),
            ),
        ]
    };
    let labels = [
        t!("risk.total"),
        t!("risk.annual"),
        t!("risk.volatility"),
        t!("risk.drawdown"),
        t!("risk.sharpe"),
    ];
    let mine_cells = cells(mine);
    let other_cells = benchmark.map(|(_, stats)| cells(stats));
    let rows = labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let mut row = vec![Cell::from(label.clone()), mine_cells[index].clone()];
            if let Some(other) = &other_cells {
                row.push(other[index].clone());
            }
            row
        })
        .collect();
    let mut columns = vec![
        Column::left(t!("pdf.risk.metric"), 1.2),
        Column::right(t!("analysis.portfolio"), 1.2),
    ];
    if let Some((name, _)) = benchmark {
        columns.push(Column::right(name.clone(), 1.2));
    }
    let mut note = t!("pdf.risk.range", from = date(from), to = date(to)).into_owned();
    if let Some(drawdown) = mine.max_drawdown {
        let recovered = drawdown.recovered.map_or_else(
            || t!("risk.not_recovered"),
            |day| t!("risk.recovered", date = date(day)),
        );
        note.push_str(&t!(
            "pdf.risk.drawdown",
            peak = date(drawdown.peak),
            trough = date(drawdown.trough),
            recovered = recovered
        ));
    }
    vec![
        Block::Table(Table {
            columns,
            rows,
            total: None,
        }),
        Block::Note(note),
    ]
}

fn table(columns: Vec<Column>, rows: Vec<Vec<Cell>>) -> Block {
    Block::Table(Table {
        columns,
        rows,
        total: None,
    })
}

impl Shell {
    /// 按当前账本和工具数据整理结单。账本里没有记录时返回原因。
    pub fn build_statement(&self, cx: &Context<Self>) -> Result<Statement, String> {
        let ledger_model = self.ledger.read(cx);
        let ledger = ledger_model.ledger();
        let snapshots = ledger.snapshots();
        let (Some(first), Some(latest)) = (snapshots.first(), snapshots.last()) else {
            return Err(t!("pdf.no_records").into_owned());
        };
        let preferences = self.preferences.read(cx);
        let currency = preferences.currency().fiat();
        let book = self.market.read(cx).book();
        let today = crate::tools::today();
        let money = |amount: Decimal| ui::money(amount, currency, false);

        let values = valuation::value_snapshot(latest, book, currency, Basis::SnapshotDate);
        let previous = snapshots
            .len()
            .checked_sub(2)
            .and_then(|index| snapshots.get(index));
        let previous_values =
            previous.map(|s| valuation::value_snapshot(s, book, currency, Basis::SnapshotDate));
        let history = valuation::history(ledger, book, currency);
        let net = values.net_worth();
        let assets = values.assets();
        let liabilities = values.liabilities();

        let mut sections = Vec::new();

        // —— 摘要 ——
        let mut first_row = vec![
            Metric::new(t!("overview.net_worth"), money(net)),
            Metric::new(t!("allocation.total_assets"), money(assets)),
            Metric::new(t!("pdf.total_liabilities"), money(liabilities)),
        ];
        if let Some(previous) = &previous_values {
            let (delta, percent) = valuation::change(previous.net_worth(), net);
            first_row.push(
                Metric::new(t!("overview.since_last"), signed_money(delta, currency))
                    .note(percent.map_or_else(String::new, |p| format::percent(p, true)))
                    .tone(tone(delta)),
            );
        }
        let today_pnl = valuation::today_pnl(latest, book, currency).against_total(net);
        let holding_pnl = valuation::holding_pnl(latest, book, currency);
        let mut second_row = Vec::new();
        if today_pnl.count > 0 {
            second_row.push(
                Metric::new(
                    t!("assets.today_pnl"),
                    signed_money(today_pnl.amount, currency),
                )
                .note(
                    today_pnl
                        .percent
                        .map_or_else(String::new, |p| format::percent(p, true)),
                )
                .tone(tone(today_pnl.amount)),
            );
        }
        if holding_pnl.count > 0 {
            second_row.push(
                Metric::new(
                    t!("assets.column.pnl"),
                    signed_money(holding_pnl.amount, currency),
                )
                .note(
                    holding_pnl
                        .percent
                        .map_or_else(String::new, |p| format::percent(p, true)),
                )
                .tone(tone(holding_pnl.amount)),
            );
        }
        second_row.push(Metric::new(
            t!("pdf.record_count"),
            snapshots.len().to_string(),
        ));
        second_row.push(Metric::new(
            t!("pdf.account_count"),
            ledger.accounts().len().to_string(),
        ));
        let mut summary = vec![Block::Metrics(first_row), Block::Metrics(second_row)];
        if values.missing() > 0 || values.cost_based() > 0 {
            summary.push(Block::Note(
                t!(
                    "pdf.summary.missing",
                    missing = values.missing(),
                    cost_based = values.cost_based()
                )
                .into_owned(),
            ));
        }
        sections.push(Section {
            title: t!("pdf.section.summary").into_owned(),
            blocks: summary,
        });

        // —— 净资产走势 ——
        if history.len() >= 2 {
            let series: Vec<f64> = history
                .iter()
                .map(|p| p.net_worth.to_f64().unwrap_or_default())
                .collect();
            let (low, high) = series
                .iter()
                .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            let pad = ((high - low) * 0.08).max(1.0);
            let (low, high) = ((low - pad).max(low.min(0.0)), high + pad);
            let ticks = (0..=4)
                .map(|i| {
                    let value = low + (high - low) * f64::from(i) / 4.0;
                    (value, format::integer_tick(value))
                })
                .collect();
            let last = history.len() - 1;
            let x_labels = [0, last / 2, last]
                .into_iter()
                .map(|i| {
                    (
                        i as f32 / last as f32,
                        history[i].date.format("%Y-%m").to_string(),
                    )
                })
                .collect();
            let recent: Vec<_> = history.iter().rev().take(12).collect();
            let rows = recent
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    let before = history.get(history.len().wrapping_sub(index + 2));
                    let change = before
                        .filter(|_| history.len() >= index + 2)
                        .map(|b| valuation::change(b.net_worth, point.net_worth));
                    vec![
                        Cell::from(date(point.date)),
                        Cell::from(money(point.net_worth)),
                        Cell::from(money(point.assets)),
                        Cell::from(money(point.liabilities)),
                        change.map_or_else(
                            || Cell::toned("—", Tone::Muted),
                            |(delta, percent)| change_cell(delta, percent, currency),
                        ),
                    ]
                })
                .collect();
            sections.push(Section {
                title: t!("pdf.section.net_worth").into_owned(),
                blocks: vec![
                    Block::Chart(Chart {
                        values: series,
                        ticks,
                        x_labels,
                    }),
                    Block::Heading(t!("pdf.recent_records").into_owned()),
                    table(
                        vec![
                            Column::left(t!("pdf.column.date"), 1.0),
                            Column::right(t!("overview.net_worth"), 1.4),
                            Column::right(t!("allocation.total_assets"), 1.4),
                            Column::right(t!("pdf.total_liabilities"), 1.2),
                            Column::right(t!("allocation.column.change"), 1.8),
                        ],
                        rows,
                    ),
                ],
            });
        }

        // —— 收益与风险 ——
        let growth = valuation::time_weighted_returns(ledger, book, currency, first.date());
        if let Some(mine) = valuation::risk_stats(&growth) {
            let dates: Vec<NaiveDate> = growth.iter().map(|(date, _)| *date).collect();
            let benchmark = preferences.benchmark().and_then(|symbol| {
                let series = valuation::benchmark_returns(book, symbol, &dates)?;
                let stats = valuation::risk_stats(&series)?;
                Some((
                    crate::trends::benchmark_name(symbol, preferences.followed_quotes()),
                    stats,
                ))
            });
            sections.push(Section {
                title: t!("risk.title").into_owned(),
                blocks: risk_blocks(&mine, benchmark.as_ref(), first.date(), latest.date()),
            });
        }

        // —— 资产配置 ——
        let mut allocation = Vec::new();
        let classes = valuation::class_totals(latest, &values);
        let positive: Decimal = classes
            .iter()
            .filter(|(class, _)| **class != AssetClass::Liability)
            .map(|(_, v)| *v)
            .filter(|v| v.is_sign_positive())
            .sum();
        let to_bars = |entries: Vec<(String, Decimal)>| -> Vec<Bar> {
            entries
                .into_iter()
                .map(|(label, value)| Bar {
                    label,
                    fraction: valuation::percent_of(value, positive)
                        .and_then(|p| (p / Decimal::ONE_HUNDRED).to_f32())
                        .unwrap_or_default(),
                    value: format!("{} · {}", money(value), share(value, positive)),
                })
                .collect()
        };
        let mut by_class: Vec<(String, Decimal)> = classes
            .iter()
            .filter(|(class, value)| **class != AssetClass::Liability && value.is_sign_positive())
            .map(|(class, value)| (ui::asset_class_label(*class).to_string(), *value))
            .collect();
        by_class.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        if !by_class.is_empty() {
            allocation.push(Block::Heading(t!("pdf.by_class").into_owned()));
            allocation.push(Block::Bars(to_bars(by_class)));
        }
        for (title, dimension) in [
            (t!("pdf.by_region"), Dimension::Region),
            (t!("pdf.by_currency"), Dimension::Currency),
        ] {
            let slices = valuation::distribution(ledger, latest, book, currency, dimension);
            if !slices.is_empty() {
                allocation.push(Block::Heading(title.into_owned()));
                allocation.push(Block::Bars(to_bars(
                    slices.into_iter().map(|s| (s.label, s.value)).collect(),
                )));
            }
        }
        if !allocation.is_empty() {
            sections.push(Section {
                title: t!("pdf.section.allocation").into_owned(),
                blocks: allocation,
            });
        }

        // —— 账户 ——
        let totals = valuation::account_totals(latest, &values, previous_values.as_ref());
        let mut accounts: Vec<_> = totals.iter().collect();
        accounts.sort_by_key(|entry| std::cmp::Reverse(entry.1.value));
        let account_rows = accounts
            .iter()
            .map(|(name, total)| {
                let account = ledger.account(name);
                vec![
                    Cell::from(name.as_str()),
                    Cell::from(
                        account
                            .map_or(Cow::Borrowed("—"), |a| a.kind().label())
                            .into_owned(),
                    ),
                    Cell::from(
                        account
                            .map_or(Cow::Borrowed("—"), |a| a.region().label())
                            .into_owned(),
                    ),
                    Cell::from(money(total.value)),
                    Cell::from(share(total.value, net)),
                    total.change.map_or_else(
                        || Cell::toned("—", Tone::Muted),
                        |(delta, percent)| change_cell(delta, percent, currency),
                    ),
                ]
            })
            .collect();
        sections.push(Section {
            title: t!("overview.accounts").into_owned(),
            blocks: vec![Block::Table(Table {
                columns: vec![
                    Column::left(t!("pdf.column.account"), 2.0),
                    Column::left(t!("pdf.column.type"), 1.2),
                    Column::left(t!("allocation.dimension.region"), 0.9),
                    Column::right(t!("quotes.market_value"), 1.5),
                    Column::right(t!("pdf.column.share"), 1.0),
                    Column::right(t!("allocation.column.change"), 2.0),
                ],
                rows: account_rows,
                total: Some(vec![
                    Cell::from(t!("pdf.total")),
                    Cell::from(""),
                    Cell::from(""),
                    Cell::from(money(net)),
                    Cell::from(""),
                    Cell::from(""),
                ]),
            })],
        });

        // —— 持仓明细 ——
        let position_rows: Vec<Vec<Cell>> = latest
            .positions()
            .iter()
            .zip(values.positions())
            .map(|(position, valued)| {
                let pnl = valuation::position_holding_pnl(
                    position.holding(),
                    book,
                    currency,
                    latest.date(),
                );
                let note = match valued.source() {
                    valuation::Source::Missing => t!("pdf.note.missing"),
                    valuation::Source::Cost => t!("pdf.note.cost"),
                    _ => Cow::Borrowed(""),
                };
                vec![
                    Cell::from(position.account()),
                    Cell::from(valued.label()),
                    valued.value().map_or_else(
                        || Cell::toned("—", Tone::Muted),
                        |value| Cell::from(money(value)),
                    ),
                    Cell::from(valued.value().map_or_else(String::new, |v| share(v, net))),
                    if pnl.count > 0 {
                        change_cell(pnl.amount, pnl.percent, currency)
                    } else {
                        Cell::toned("—", Tone::Muted)
                    },
                    Cell::toned(note, Tone::Muted),
                ]
            })
            .collect();
        sections.push(Section {
            title: t!("pdf.section.positions", date = date(latest.date())).into_owned(),
            blocks: vec![table(
                vec![
                    Column::left(t!("pdf.column.account"), 1.5),
                    Column::left(t!("pdf.column.holding"), 2.2),
                    Column::right(t!("quotes.market_value"), 1.4),
                    Column::right(t!("pdf.column.share"), 1.0),
                    Column::right(t!("assets.column.pnl"), 2.0),
                    Column::left(t!("pdf.column.note"), 0.8),
                ],
                position_rows,
            )],
        });

        // —— 股息 ——
        let dividends = valuation::dividend_income(latest, book, currency, today);
        if !dividends.rows.is_empty() {
            let rows = dividends
                .rows
                .iter()
                .map(|row| {
                    vec![
                        Cell::from(row.symbol.as_str()),
                        Cell::from(row.quantity.normalize().to_string()),
                        Cell::from(t!(
                            "dividends.trailing.value",
                            amount = ui::money(row.per_share, row.currency, false),
                            count = row.count
                        )),
                        Cell::from(
                            row.yield_percent
                                .map_or("—".to_owned(), |p| format::percent(p, false)),
                        ),
                        row.annual.map_or_else(
                            || Cell::toned(t!("pdf.no_rate"), Tone::Muted),
                            |amount| Cell::from(money(amount)),
                        ),
                    ]
                })
                .collect();
            let mut blocks = vec![
                Block::Metrics(vec![
                    Metric::new(t!("overview.dividends"), money(dividends.total)),
                    Metric::new(t!("pdf.dividend_stocks"), dividends.rows.len().to_string()),
                ]),
                Block::Table(Table {
                    columns: vec![
                        Column::left(t!("pdf.column.symbol"), 1.2),
                        Column::right(t!("pdf.column.shares"), 1.0),
                        Column::right(t!("pdf.column.per_share"), 1.8),
                        Column::right(t!("dividends.yield"), 0.9),
                        Column::right(t!("overview.dividends"), 1.4),
                    ],
                    rows,
                    total: Some(vec![
                        Cell::from(t!("pdf.total")),
                        Cell::from(""),
                        Cell::from(""),
                        Cell::from(""),
                        Cell::from(money(dividends.total)),
                    ]),
                }),
            ];
            let mut note = t!(
                "pdf.dividends.note",
                today = date(today),
                recorded = date(latest.date())
            )
            .into_owned();
            if dividends.missing > 0 {
                note.push_str(&t!("pdf.dividends.missing", count = dividends.missing));
            }
            blocks.push(Block::Note(note));
            sections.push(Section {
                title: t!("pdf.section.dividends").into_owned(),
                blocks,
            });
        }

        // —— 定期存单 ——
        let terms = valuation::term_rows(latest, book, currency, today);
        if !terms.is_empty() {
            let rows = terms
                .iter()
                .map(|term| {
                    vec![
                        Cell::from(term.name.as_str()),
                        Cell::from(term.account.as_str()),
                        Cell::from(ui::money(term.amount, term.currency, false)),
                        Cell::from(date(term.maturity)),
                        Cell::from(if term.days_left >= 0 {
                            t!("pdf.term.days_left", days = term.days_left).into_owned()
                        } else {
                            t!("pdf.term.days_past", days = -term.days_left).into_owned()
                        }),
                        term.expected_return.map_or_else(
                            || Cell::toned("—", Tone::Muted),
                            |amount| {
                                Cell::toned(ui::money(amount, term.currency, false), Tone::Rise)
                            },
                        ),
                    ]
                })
                .collect();
            sections.push(Section {
                title: t!("pdf.section.terms").into_owned(),
                blocks: vec![table(
                    vec![
                        Column::left(t!("assets.column.name"), 2.0),
                        Column::left(t!("pdf.column.account"), 1.5),
                        Column::right(t!("assets.term.principal"), 1.4),
                        Column::right(t!("assets.term.maturity"), 1.2),
                        Column::right(t!("pdf.column.remaining"), 1.0),
                        Column::right(t!("assets.term.interest"), 1.4),
                    ],
                    rows,
                )],
            });
        }

        // —— 回顾 ——
        let years = valuation::review(&history, Period::Year);
        let months: Vec<_> = valuation::review(&history, Period::Month)
            .into_iter()
            .take(12)
            .collect();
        let review_table = |rows: &[valuation::ReviewRow]| {
            table(
                vec![
                    Column::left(t!("review.period"), 1.0),
                    Column::right(t!("review.start"), 1.5),
                    Column::right(t!("review.end"), 1.5),
                    Column::right(t!("review.change"), 2.0),
                ],
                rows.iter()
                    .map(|row| {
                        vec![
                            Cell::from(row.label.as_str()),
                            Cell::from(money(row.start)),
                            Cell::from(money(row.end)),
                            change_cell(row.change, row.percent, currency),
                        ]
                    })
                    .collect(),
            )
        };
        if !years.is_empty() {
            let mut blocks = vec![
                Block::Heading(t!("pdf.review.years").into_owned()),
                review_table(&years),
            ];
            if !months.is_empty() {
                blocks.push(Block::Heading(t!("pdf.review.months").into_owned()));
                blocks.push(review_table(&months));
            }
            sections.push(Section {
                title: t!("analysis.tab.review").into_owned(),
                blocks,
            });
        }

        // —— 工具 ——
        let data = self.tools_data(cx);
        let convert = crate::tools::converter(book, today, currency);

        if !data.plans.is_empty() {
            let series_for = |plan: &tools::Plan| crate::tools::plan_series(ledger, book, plan);
            let rows = data
                .plans
                .iter()
                .map(|stored| {
                    let plan = &stored.value;
                    let progress = plan.progress(&series_for(plan), today);
                    let (status, saved, percent) = match &progress {
                        Some(p) => (
                            match p.status {
                                PlanStatus::NotStarted => t!("plan.status.not_started"),
                                PlanStatus::Active => t!("plan.status.active"),
                                PlanStatus::Achieved => t!("plan.status.achieved"),
                                PlanStatus::Missed => t!("plan.status.missed"),
                            },
                            ui::money(p.saved, plan.currency, false),
                            format!("{:.0}%", (p.fraction * Decimal::ONE_HUNDRED).round_dp(0)),
                        ),
                        None => (t!("plan.status.no_record"), "—".to_owned(), "—".to_owned()),
                    };
                    vec![
                        Cell::from(plan.name.as_str()),
                        Cell::from(t!(
                            "common.date_range",
                            from = date(plan.start),
                            to = date(plan.end)
                        )),
                        Cell::from(ui::money(plan.goal.amount(), plan.currency, false)),
                        Cell::from(saved),
                        Cell::from(percent),
                        Cell::from(status),
                    ]
                })
                .collect();
            sections.push(Section {
                title: t!("pdf.section.plans").into_owned(),
                blocks: vec![table(
                    vec![
                        Column::left(t!("pdf.column.plan"), 1.6),
                        Column::left(t!("review.period"), 2.2),
                        Column::right(t!("pdf.column.goal"), 1.3),
                        Column::right(t!("pdf.column.saved"), 1.3),
                        Column::right(t!("pdf.column.progress"), 0.8),
                        Column::right(t!("pdf.column.status"), 0.9),
                    ],
                    rows,
                )],
            });
        }

        if !data.items.is_empty() {
            let mut spent_total = Decimal::ZERO;
            let mut per_day_total = Decimal::ZERO;
            let mut missing = 0;
            let rows = data
                .items
                .iter()
                .map(|stored| {
                    let item = &stored.value;
                    let cost = item.cost(today, &convert);
                    if let Some(cost) = cost {
                        spent_total += cost.net;
                        if item.in_hand() {
                            per_day_total += cost.per_day;
                        }
                    } else {
                        missing += 1;
                    }
                    let status = match &item.status {
                        ItemStatus::InUse => t!("item.status.in_use"),
                        ItemStatus::Idle => t!("item.status.idle"),
                        ItemStatus::Sold { .. } => t!("item.status.sold"),
                        ItemStatus::Used { .. } => t!("item.status.used"),
                    };
                    vec![
                        Cell::from(item.name.as_str()),
                        Cell::from(date(item.first_purchase())),
                        Cell::from(item.purchases.len().to_string()),
                        cost.map_or_else(
                            || Cell::toned(t!("pdf.no_rate"), Tone::Muted),
                            |c| Cell::from(money(c.net)),
                        ),
                        cost.map_or_else(
                            || Cell::toned("—", Tone::Muted),
                            |c| Cell::from(money(c.per_day)),
                        ),
                        Cell::from(status),
                        Cell::from(item.warranty_until.map_or_else(String::new, date)),
                    ]
                })
                .collect();
            let mut blocks = vec![Block::Metrics(vec![
                Metric::new(t!("pdf.item_count"), data.items.len().to_string()),
                Metric::new(t!("pdf.net_spent"), money(spent_total)),
                Metric::new(t!("pdf.daily_cost_in_use"), money(per_day_total)),
            ])];
            blocks.push(table(
                vec![
                    Column::left(t!("pdf.column.item"), 2.0),
                    Column::right(t!("pdf.column.first_purchase"), 1.2),
                    Column::right(t!("pdf.column.purchases"), 0.9),
                    Column::right(t!("pdf.net_spent"), 1.3),
                    Column::right(t!("pdf.column.daily_cost"), 1.2),
                    Column::left(t!("pdf.column.status"), 0.9),
                    Column::right(t!("pdf.column.warranty"), 1.2),
                ],
                rows,
            ));
            if missing > 0 {
                blocks.push(Block::Note(
                    t!("pdf.items.missing", count = missing).into_owned(),
                ));
            }
            sections.push(Section {
                title: t!("nav.items").into_owned(),
                blocks,
            });
        }

        let recurring: Vec<&tools::Recurring> = data
            .liabilities
            .iter()
            .filter_map(|stored| match &stored.value {
                tools::Liability::Recurring(recurring) => Some(recurring),
                _ => None,
            })
            .collect();
        if !recurring.is_empty() {
            let mut month = Decimal::ZERO;
            let rows = recurring
                .iter()
                .map(|item| {
                    let effective = item.is_effective(today);
                    if effective && let Some(v) = convert(item.per_month(), item.currency) {
                        month += v;
                    }
                    let state = match item.state(today) {
                        RecurringState::Active => t!("pdf.recurring.active").into_owned(),
                        RecurringState::Ending(on) => {
                            t!("pdf.recurring.until", date = date(on)).into_owned()
                        }
                        RecurringState::Ended => t!("pdf.recurring.ended").into_owned(),
                    };
                    let kind = match &item.platform {
                        Some(platform) => platform.label().into_owned(),
                        None => item.category.label().into_owned(),
                    };
                    vec![
                        Cell::from(item.name.as_str()),
                        Cell::from(kind),
                        Cell::from(format!(
                            "{} / {}",
                            ui::money(item.amount, item.currency, false),
                            item.cycle.label()
                        )),
                        Cell::from(
                            item.next_payment(today)
                                .map_or_else(|| "—".to_owned(), date),
                        ),
                        Cell::toned(
                            state,
                            if effective {
                                Tone::Neutral
                            } else {
                                Tone::Muted
                            },
                        ),
                    ]
                })
                .collect();
            sections.push(Section {
                title: t!("liabilities.recurring").into_owned(),
                blocks: vec![
                    Block::Metrics(vec![
                        Metric::new(t!("pdf.recurring.monthly"), money(month)),
                        Metric::new(t!("pdf.recurring.yearly"), money(month * Decimal::from(12))),
                    ]),
                    table(
                        vec![
                            Column::left(t!("assets.column.name"), 2.0),
                            Column::left(t!("pdf.column.type"), 1.3),
                            Column::right(t!("pdf.column.amount_cycle"), 1.8),
                            Column::right(t!("pdf.column.next_payment"), 1.2),
                            Column::right(t!("pdf.column.status"), 1.5),
                        ],
                        rows,
                    ),
                ],
            });
        }

        let debts: Vec<_> = data
            .liabilities
            .iter()
            .filter(|stored| !matches!(stored.value, tools::Liability::Recurring(_)))
            .collect();
        if !debts.is_empty() {
            let rows = debts
                .iter()
                .map(|stored| {
                    let liability = &stored.value;
                    let (kind, detail) = match liability {
                        tools::Liability::CreditCard(card) => (
                            t!("liability.credit_card"),
                            t!(
                                "pdf.liability.limit",
                                amount = ui::money(card.limit, card.currency, false)
                            )
                            .into_owned(),
                        ),
                        // 已在上面过滤掉，单独成章。
                        tools::Liability::Recurring(recurring) => {
                            (recurring.category.label(), String::new())
                        }
                        tools::Liability::Loan(loan) => (
                            loan.kind.label(),
                            t!(
                                "pdf.liability.loan",
                                method = loan.method.label(),
                                months = loan.months
                            )
                            .into_owned(),
                        ),
                    };
                    let next = liability
                        .dues(today)
                        .into_iter()
                        .find(|due| !due.settled)
                        .map_or_else(
                            || "—".to_owned(),
                            |due| {
                                due.amount.map_or_else(
                                    || date(due.date),
                                    |amount| {
                                        format!(
                                            "{}  {}",
                                            date(due.date),
                                            ui::money(amount, due.currency, false)
                                        )
                                    },
                                )
                            },
                        );
                    vec![
                        Cell::from(liability.name()),
                        Cell::from(kind),
                        Cell::from(detail),
                        Cell::from(ui::money(
                            liability.owed(today),
                            liability.currency(),
                            false,
                        )),
                        Cell::from(next),
                    ]
                })
                .collect();
            sections.push(Section {
                title: t!("nav.liabilities").into_owned(),
                blocks: vec![
                    table(
                        vec![
                            Column::left(t!("assets.column.name"), 1.8),
                            Column::left(t!("pdf.column.type"), 0.9),
                            Column::left(t!("pdf.column.detail"), 2.0),
                            Column::right(t!("pdf.column.owed"), 1.6),
                            Column::right(t!("pdf.column.next_payment"), 2.0),
                        ],
                        rows,
                    ),
                    Block::Note(t!("pdf.liabilities.note").into_owned()),
                ],
            });
        }

        if !data.gifts.is_empty() {
            let all = tools::totals(data.gifts.iter().map(|s| &s.value), &convert);
            let year = tools::totals(
                data.gifts
                    .iter()
                    .map(|s| &s.value)
                    .filter(|gift| gift.date.year() == today.year()),
                &convert,
            );
            let year_note = |value: Decimal| t!("pdf.gifts.this_year", amount = money(value));
            let mut people: Vec<(&tools::Contact, tools::Balance)> = data
                .contacts
                .iter()
                .zip(tools::balances(
                    &data.contacts,
                    &data.gifts,
                    tools::Period::All,
                    &convert,
                ))
                .filter(|(_, balance)| balance.totals.count() > 0)
                .map(|(stored, balance)| (&stored.value, balance))
                .collect();
            people.sort_by_key(|(_, balance)| std::cmp::Reverse(balance.difference().abs()));
            let people_rows = people
                .iter()
                .take(30)
                .map(|(contact, balance)| {
                    let difference = balance.difference();
                    vec![
                        Cell::from(contact.name.as_str()),
                        Cell::from(contact.relation.label()),
                        Cell::from(money(balance.totals.received)),
                        Cell::from(money(balance.totals.given)),
                        Cell::toned(
                            signed_money(difference, currency),
                            if difference.is_zero() {
                                Tone::Muted
                            } else {
                                Tone::Neutral
                            },
                        ),
                        Cell::from(balance.last.map_or_else(|| "—".to_owned(), date)),
                    ]
                })
                .collect();
            let mut recent: Vec<&tools::Gift> = data.gifts.iter().map(|s| &s.value).collect();
            recent.sort_by_key(|gift| std::cmp::Reverse(gift.date));
            let recent_rows = recent
                .iter()
                .take(30)
                .map(|gift| {
                    let present = match &gift.present {
                        tools::Present::Cash { amount, currency } => {
                            ui::money(*amount, *currency, false)
                        }
                        tools::Present::Goods {
                            name,
                            value: Some(value),
                            currency,
                        } => format!("{name} · {}", ui::money(*value, *currency, false)),
                        tools::Present::Goods { name, .. } => name.clone(),
                    };
                    vec![
                        Cell::from(date(gift.date)),
                        Cell::from(gift.direction.label()),
                        Cell::from(
                            data.contact(gift.contact)
                                .map_or_else(String::new, |c| c.name.clone()),
                        ),
                        Cell::from(match &gift.note {
                            Some(note) => format!("{} · {note}", gift.occasion()),
                            None => gift.occasion().to_owned(),
                        }),
                        Cell::from(present),
                    ]
                })
                .collect();
            let mut blocks = vec![
                Block::Metrics(vec![
                    Metric::new(t!("pdf.gifts.received"), money(all.received))
                        .note(year_note(year.received)),
                    Metric::new(t!("pdf.gifts.given"), money(all.given))
                        .note(year_note(year.given)),
                    Metric::new(t!("pdf.gifts.net"), signed_money(all.net(), currency)),
                ]),
                Block::Heading(t!("pdf.gifts.by_person").into_owned()),
                table(
                    vec![
                        Column::left(t!("gifts.contact"), 1.6),
                        Column::left(t!("gifts.relation"), 0.9),
                        Column::right(t!("pdf.gifts.received"), 1.3),
                        Column::right(t!("pdf.gifts.given"), 1.3),
                        Column::right(t!("pdf.gifts.difference"), 1.3),
                        Column::right(t!("pdf.gifts.last"), 1.2),
                    ],
                    people_rows,
                ),
                Block::Heading(t!("pdf.gifts.recent").into_owned()),
                table(
                    vec![
                        Column::left(t!("pdf.column.date"), 1.1),
                        Column::left(t!("gifts.direction"), 0.8),
                        Column::left(t!("gifts.contact"), 1.4),
                        Column::left(t!("gifts.occasion"), 1.8),
                        Column::right(t!("pdf.gifts.present"), 1.8),
                    ],
                    recent_rows,
                ),
            ];
            let mut notes = vec![t!("pdf.gifts.note").into_owned()];
            if all.unvalued > 0 {
                notes.push(t!("gifts.unvalued", count = all.unvalued).into_owned());
            }
            if all.unconverted > 0 {
                notes.push(t!("gifts.unconverted", count = all.unconverted).into_owned());
            }
            blocks.push(Block::Note(notes.join(" ")));
            sections.push(Section {
                title: t!("nav.gifts").into_owned(),
                blocks,
            });
        }

        // —— 近期事项 ——
        let terms_due = self.term_dues(cx);
        let achieved = self.achieved_plans(&data, cx);
        let mut upcoming: Vec<_> = tools::candidates(&data, &terms_due, &achieved, today)
            .into_iter()
            .filter(|c| !c.resolved && c.due >= today)
            .collect();
        upcoming.sort_by_key(|c| c.due);
        if !upcoming.is_empty() {
            let rows = upcoming
                .iter()
                .take(40)
                .map(|c| {
                    vec![
                        Cell::from(date(c.due)),
                        Cell::from(kind_label(c.kind)),
                        Cell::from(c.title.as_str()),
                        Cell::from(match (c.amount, c.currency) {
                            (Some(amount), Some(code)) => ui::money(amount, code, false),
                            _ => String::new(),
                        }),
                    ]
                })
                .collect();
            sections.push(Section {
                title: t!("pdf.section.upcoming").into_owned(),
                blocks: vec![table(
                    vec![
                        Column::left(t!("pdf.column.date"), 1.1),
                        Column::left(t!("pdf.column.type"), 1.3),
                        Column::left(t!("pdf.column.event"), 3.0),
                        Column::right(t!("allocation.column.amount"), 1.4),
                    ],
                    rows,
                )],
            });
        }

        // —— 说明 ——
        sections.push(Section {
            title: t!("pdf.section.notes").into_owned(),
            blocks: vec![Block::Note(
                t!("pdf.notes", currency = currency.code()).into_owned(),
            )],
        });

        let mut meta = vec![
            (
                t!("settings.currency").into_owned(),
                currency.code().to_owned(),
            ),
            (
                t!("pdf.record_count").into_owned(),
                snapshots.len().to_string(),
            ),
            (
                t!("pdf.meta.range").into_owned(),
                t!(
                    "common.date_range",
                    from = date(first.date()),
                    to = date(latest.date())
                )
                .into_owned(),
            ),
            (
                t!("pdf.meta.valuation_date").into_owned(),
                date(latest.date()),
            ),
        ];
        if ledger_model.source() == crate::ledger_model::DataSource::Demo {
            meta.push((
                t!("pdf.meta.source").into_owned(),
                t!("status.demo").into_owned(),
            ));
        }
        let (rise, fall) = format::rise_fall(cx);
        let rgb = |color: gpui_kit::Hsla| {
            let rgba = gpui_kit::Rgba::from(color);
            [
                (rgba.r * 255.0).round() as u8,
                (rgba.g * 255.0).round() as u8,
                (rgba.b * 255.0).round() as u8,
            ]
        };
        Ok(Statement {
            brand: t!("pdf.brand").into_owned(),
            title: t!("pdf.title").into_owned(),
            subtitle: t!("pdf.as_of", date = date(latest.date())).into_owned(),
            meta,
            sections,
            footer: t!(
                "pdf.generated_at",
                time = Local::now().format("%Y-%m-%d %H:%M")
            )
            .into_owned(),
            rise: rgb(rise),
            fall: rgb(fall),
        })
    }
}
