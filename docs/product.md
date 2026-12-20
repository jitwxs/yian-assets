# Yian Assets product guide

[中文](product.zh-CN.md) · [README](../README.md)

Yian Assets is a local-first desktop ledger for recording assets over time, understanding a portfolio and keeping track of everyday financial commitments. The screenshots and README animation show the real v1.1.0 interface using the built-in demo ledger, tool data and simulated market quotes.

> v1.1.0 upgrade: opening an older database preserves a copy and creates an empty database. Old JSON backups cannot be imported directly. Keep the previous application and original data before upgrading.

## Get started

1. Install a recent stable Rust toolchain supporting edition 2024 and run `./scripts/build.sh` from the project directory.
2. On an empty ledger, select **View Demo** to explore sample data, **New** to create a record, or **Import Backup** to restore a JSON backup.
3. Record holdings by account and save a snapshot. Add snapshots periodically to build a history; choose a display currency in Settings.
4. Use Overview, Assets, Quotes and Analysis to explore your data. Demo ledger data is read-only, held in memory and not saved to your ledger; select **Exit Demo** to return.

## Overview

Overview brings together net worth, today's change and change since the previous record, estimated annual dividends and a net-worth chart. Below it a row of tiles shows total assets, liabilities, holding P&L and the change this year, followed by allocation, daily movers and accounts. The chart period can be 1M, 3M, 6M, YTD, 1Y or All; hover over the chart to see the date and amount of a record. Reminders to record a snapshot or refresh quotes sit in the top-right corner of the net-worth card. Follow the links to allocation, quotes and accounts for details.

![Overview with demo data](images/overview.png)

## Assets

Assets lists holdings grouped by asset category or account. Search accounts, types or currencies, filter the list and hide small positions. Categories include cash, term deposits, stocks, funds, crypto, gold and liabilities; term-deposit maturity information helps identify upcoming dates.

![Asset holdings](images/assets.png)

## Quotes

Quotes combines holdings and a watchlist with prices, changes, charts and statistics. Search Yahoo Finance by name or symbol to follow an instrument, inspect its chart and change the period or chart style. Dividend, yield and split information is shown where available. Refresh quotes from the status area or with the shortcut.

![Quotes and chart](images/quotes.png)

## Analysis

- **Trend** shows net worth over time, amount and time-weighted return views, benchmark comparisons, return and risk metrics, line or candlestick charts, change breakdowns and a profit calendar. Change the period and calendar view to explore different intervals.
- **Allocation** breaks holdings down by category or region, with details, a map, concentration and historical views.
- **Review** summarizes results by year or month.

![Trend analysis](images/analysis.png)

![Portfolio allocation](images/allocation.png)

## Records

Records lists snapshots by date and provides actions to review, edit and compare them. Choose **New** to enter a snapshot manually or use AI-assisted entry, then save it. Entry goes account by account: each holding is one row showing last time's figure, and you only type this time's amount or quantity, then press Return to confirm the account and move to the next. Details that rarely change, such as the name, currency, dates or APR, are edited in a side drawer opened from the holding's name; new holdings are added there too. Periodic records provide the history used throughout the app. Demo records are read-only.

![Snapshot records](images/records.png)

![Holdings table editor](images/record-editor.png)

![Holding details drawer](images/holding-details.png)

## Savings

Create multiple savings plans with a target and start and end dates. Progress is derived from ledger snapshots; active and ended plans can be reviewed separately.

![Savings plans](images/savings.png)

## Items

Keep purchase dates, prices and repurchase records for items. The app estimates daily cost and replenishment cycles; search and filters help find entries.

![Items](images/items.png)

## Liabilities

Track credit cards, recurring payments and loans. Recurring payments cover anything paid on a fixed cycle: subscriptions, rent, insurance, utilities and more. Each has a category, a cycle, the first payment date, an optional end date, auto-pay, and optionally the credit card it is charged to; subscriptions also record their platform and rent its deposit. Stopping a renewal keeps it running to the end of the current period, after which it moves to the ended list. The section totals the monthly and yearly cost. Credit cards include statement and payment dates; mortgages include a repayment schedule. Upcoming payments can be marked paid, and the page shows liability progress and details.

![Liabilities](images/liabilities.png)

![Recurring payments](images/recurring-payments.png)

## Gifts

Record gifts given and received: the direction, date, occasion, person, an optional note, and either a cash amount or an item with an optional estimated value. Occasions are not preset: type your own (such as Wedding or Housewarming), and the form lists the ones you have used before so you can pick one. People have their own records with a relationship (family, friend, colleague and so on). Typing a name in the form suggests existing people; once a person is chosen, the form shows how many gifts you have exchanged, the totals each way and the most recent one, to help decide an amount. A new name asks for a relationship and is added when you save. When adding, **Save and add another** keeps the date, occasion and direction for the next entry.

Choose this year, last year or all time to total gifts received, gifts given, the net and the number of people. Items without a value and gifts without an exchange rate are noted and left out of the amounts. **By person** lists what each person gave and received and who gave more, sorted by most recent or by difference; open a person to see every gift with them or give one. **By event** groups gifts on the same day with the same occasion, showing counts, totals and how many have been returned; open an event to add another gift to it. **All gifts** lists everything by date and can be limited to received or given. A gift received counts as returned once you later give that person a gift; the row menu offers **Give one back**. Deleting a person deletes their gifts too.

![Gift records](images/gifts.png)

## Cash flow

Starting from cash in the latest snapshot, project daily balances over the next 30 days, 90 days, 6 months or year from card payments, recurring payments (including subscriptions), loan payments and maturing deposits. A recurring payment charged to a credit card is counted on that card's due date. The top of the page shows opening cash, the lowest balance and when it occurs, the closing balance, and the net change; a stepped chart plots each end-of-day balance with a zero line. Under Cash, choose which accounts count as opening cash and whether maturing deposit principal becomes cash. Scheduled movements are listed by date with each amount and the end-of-day balance; overdue items are assumed payable today. Select a row to open the liability or deposit behind it. Entries with unknown amounts or missing exchange rates are called out. With amounts hidden, the chart is not shown.

![Cash flow forecast](images/cash-flow.png)

## Statement, sharing and notifications

Statement provides a scrollable preview and PDF export, including a summary, net-worth history, return and risk, allocation, accounts and holdings, dividends, term deposits, reviews, tools and upcoming items. A return-sharing poster can also be exported. The status-bar bell surfaces upcoming notices, including due dates.

![Statement preview](images/statement.png)

## Settings, data and privacy

Choose English, Simplified Chinese or Traditional Chinese (or follow the system), display currency, gain/loss colors and appearance. Privacy mode hides amounts and can automatically hide them when leaving the app. Settings also provides backup import/export, cache clearing and a manual update check. The app checks published GitHub releases at startup; when a compatible package is available, open its release page to download and install it manually.

![Settings](images/settings.png)

In Settings → Local backups, choose a backup folder, including a synced iCloud folder, or configure WebDAV with an existing HTTPS folder URL, account and app password. Test the connection before saving to verify folder access. Local backups and Cloud backups each have a daily automatic backup switch. Pausing either keeps its configuration. Jianguoyun provides app passwords in Account Info → Security Options. Nextcloud lists the WebDAV address in Files settings. The app creates a full JSON backup on the first launch each local calendar day and when an open app crosses midnight. Each destination shows its last successful date and offers a retry after failure. To restore from WebDAV, download the dated JSON file and select Import Backup. Destination settings stay on this device and the system credential store holds the app password.

![WebDAV configuration and connection test](images/webdav.png)

The ledger, settings, market cache and tool data are stored locally in SQLite. Market data and symbol search requests include instrument codes, dates or search terms, not holding amounts or quantities. Update checks contact GitHub and do not include ledger data. JSON exports contain all saved local data, including the ledger, tools, settings, watchlist, notification history and market cache. Demo data and unsaved edits are excluded. Importing a full backup replaces the saved data and keeps a local database copy first. Backups must come from the same data version; backups from earlier versions, including the old version 3 format, can no longer be imported. JSON backups are unencrypted and may contain financial information: store them securely.

## Keyboard shortcuts

Use Command on macOS or Ctrl on Windows and Linux:

| Shortcut | Action |
| --- | --- |
| 1–5 | Overview, Assets, Quotes, Analysis, Records |
| 6–9 | Savings, Items, Liabilities, Gifts |
| N / S | New record / save record |
| K | Command palette |
| Shift+H | Hide or show amounts |
| R | Refresh quotes |
| Shift+I / Shift+E | Import / export backup |
| , / Q | Settings / quit |
