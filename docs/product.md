# Yian Assets product guide

Yian Assets brings periodic asset records, market context and everyday financial tracking into one desktop workspace. It is designed around snapshots: record what you hold at a point in time, then use subsequent records to review how the picture changes.

[English README](../README.md) · [中文 README](../README.zh-CN.md)

## Get started

1. Run the app as described in the [README](../README.md#try-it).
2. On an empty ledger, choose **View Demo** to explore sample records, or choose **New** to create your own record. An existing JSON backup can also be imported.
3. Add holdings by account and save a snapshot. Add subsequent records periodically to build a history.
4. Use Overview, Assets and Analysis to review the resulting picture. Settings controls the display currency, language, appearance, privacy and backups.

Demo ledger data is read-only and held in memory. Exit Demo returns to your own ledger. Screenshots on this page were captured from the running app using demo data; quotes and dates can vary.

## Overview and holdings

Overview brings together net worth, changes, estimated annual dividends, history, allocation and accounts. Assets groups holdings by category or account and offers search and filters. Quotes shows held and watched instruments, charts and statistics; search can add instruments to the watchlist.

![Overview showing demo holdings and net worth](images/overview.png)

## Analysis

Trend offers value and time-weighted return views, benchmark comparison, return and risk metrics, and a profit calendar. Allocation explores categories, regions, concentration and history. Review summarizes periods by month or year.

![Trend analysis with demo data](images/analysis.png)

## Records and everyday tools

Records lets you create, edit and compare snapshots, with manual and AI-assisted entry. Savings tracks goals against ledger snapshots. Items tracks purchases and repurchases; Subscriptions summarizes recurring costs; Liabilities tracks credit cards, rent and mortgages. The notification bell surfaces upcoming dates.

Statement provides an in-app preview and PDF export covering the ledger, analysis and tools. A share poster is also available for returns.

## Data and privacy

The app stores the ledger, settings, quote cache and tool data locally in SQLite. Market data and symbol search use network requests containing instrument codes, dates or search terms, rather than holding amounts or quantities. Privacy mode hides amounts and can hide them when leaving the app.

Settings supports JSON backup export and import. Backups use the current version 3 format and include tool data and the watchlist. Keep exported files safe: they can contain personal financial information.

## Shortcuts

Use Command on macOS or Ctrl on Windows and Linux:

| Shortcut | Action |
| --- | --- |
| 1–5 | Overview, Assets, Quotes, Analysis, Records |
| 6–9 | Savings, Items, Subscriptions, Liabilities |
| N / S | New record / save record |
| K | Command palette |
| Shift+H | Hide or show amounts |
| R | Refresh quotes |
| Shift+I / Shift+E | Import / export backup |
| , / Q | Settings / quit |
