# Yian Assets

[![Release](https://img.shields.io/github/v/release/jitwxs/yian-assets)](https://github.com/jitwxs/yian-assets/releases/latest)
[![GitHub stars](https://img.shields.io/github/stars/jitwxs/yian-assets)](https://github.com/jitwxs/yian-assets/stargazers)
[![Downloads](https://img.shields.io/github/downloads/jitwxs/yian-assets/total)](https://github.com/jitwxs/yian-assets/releases)
[![Check](https://github.com/jitwxs/yian-assets/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/jitwxs/yian-assets/actions/workflows/check.yml)

A local-first desktop asset ledger for seeing your financial picture over time. Record holdings across accounts, follow their value, and explore your allocation and progress without creating an account.

[简体中文](README.zh-CN.md) · [Product guide](docs/product.md)

![Yian Assets v1.1.0 demo showing the overview, holdings, quotes, records, gifts, cash flow and backups](docs/images/demo.gif)

## What you can do

- Record periodic snapshots of holdings across accounts and currencies.
- Follow net worth, market quotes, dividends and portfolio allocation.
- Explore trends, returns, risk, historical allocation and periodic reviews.
- Track savings goals, purchases, liabilities (credit cards, loans and recurring payments such as subscriptions and rent) and gifts alongside your ledger.
- Forecast cash flow over 30 days, 90 days, six months or one year.
- Preview a statement and export it as a PDF; create full JSON backups manually or automatically each day to a local folder or WebDAV server.
- Hide amounts with privacy mode and navigate quickly with the command palette.

Built with Rust and [gpui-kit](https://gpui-kit.com) for macOS, Windows and Linux. The interface supports English, Simplified Chinese and Traditional Chinese.

## Upgrading from v1.0.0

v1.1.0 uses database schema v10. On first launch with an older database, the app preserves a copy in the data directory and creates an empty database. Old JSON backups are incompatible. Keep your previous application and original data before upgrading. Historical data needs conversion to the new schema before import. See the [v1.1.0 release notes](docs/releases/v1.1.0.md).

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

The ledger, settings and market cache are stored locally in SQLite. Market lookup and quote requests send instrument identifiers, dates or search terms to the market data provider; they do not send your holdings quantities or amounts. At startup and when requested in Settings, the app checks GitHub Releases for updates; no ledger data is included. Backups are JSON files and can contain your financial data, so store them securely. Daily cloud backups send the full JSON file to the HTTPS WebDAV destination you configure. Credentials are kept in the system credential store. See [Data and privacy](docs/product.md#settings-data-and-privacy) for details.

### Selecting a build target

`./scripts/build.sh build` builds for the host. To select a Rust target explicitly:

```sh
rustup target add aarch64-apple-darwin
./scripts/build.sh build --target aarch64-apple-darwin
./scripts/build.sh build --target x86_64-unknown-linux-gnu
```

For all three desktop packages, open **Actions → build desktop packages → Run workflow** on GitHub. The manually triggered workflow builds macOS ARM64, Windows x64 and Linux x64 on their respective hosted runners. Download the archives from the completed run's Artifacts section within seven days. These are unsigned portable builds (the macOS app has an ad hoc signature), not installers; test each on its target system before distribution.

To prepare a release, set the workspace version, commit it, and push a matching stable tag such as `v0.1.1`. Once all three builds succeed, the workflow creates a draft GitHub Release with the packages and `SHA256SUMS`. Review and test the exact packages, signatures and release notes before publishing the draft. The app checks published stable releases and links to the release page; installing an update remains a manual step. The checksums detect corruption but do not authenticate the publisher.

Archives are written to `dist/`; explicit targets include the complete target triple in the name. Cross-compiling also requires the matching Rust target, C/C++ compiler, linker, target native libraries and sysroot, and appropriate Cargo and pkg-config configuration. The script does not install these. Windows MSVC targets require the Windows SDK and MSVC toolchain; packaging a macOS app requires macOS `codesign`. Cross-platform builds and execution have not yet been verified; test packages on their target systems.
