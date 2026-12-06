# Yian Assets

A local-first desktop asset ledger for seeing your financial picture over time. Record holdings across accounts, follow their value, and explore your allocation and progress without creating an account.

[简体中文](README.zh-CN.md) · [Product guide](docs/product.md)

![Yian Assets overview with demo data](docs/images/overview.png)

## What you can do

- Record periodic snapshots of holdings across accounts and currencies.
- Follow net worth, market quotes, dividends and portfolio allocation.
- Explore trends, returns, risk, historical allocation and periodic reviews.
- Track savings goals, purchases, subscriptions and liabilities alongside your ledger.
- Preview a statement and export it as a PDF; export and import JSON backups.
- Hide amounts with privacy mode and navigate quickly with the command palette.

Built with Rust and [gpui-kit](https://gpui-kit.com) for macOS, Windows and Linux. The interface supports English, Simplified Chinese and Traditional Chinese.

## Try it

Install a recent stable Rust toolchain with support for edition 2024, then run:

```sh
./scripts/build.sh
```

On an empty ledger, select **View Demo** to explore the app with sample data. Demo ledger data is held in memory and is read-only; it is not saved to your ledger. See the [product guide](docs/product.md) for the workflow and screenshots.

## Build and develop

```sh
./scripts/build.sh release  # Run an optimized build
./scripts/build.sh build    # Build and package into dist/
./scripts/build.sh test     # Run tests
./scripts/build.sh check    # Check formatting, lint and test
```

The workspace separates the ledger, market data, valuation, tools, storage, statement, poster and desktop UI into crates. UI translations live in each crate's `locales/*.yml`.

## Your data

The ledger, settings and market cache are stored locally in SQLite. Market lookup and quote requests send instrument identifiers, dates or search terms to the market data provider; they do not send your holdings quantities or amounts. Backups are JSON files and can contain your financial data, so store them securely. See [Data and privacy](docs/product.md#data-and-privacy) for details.
