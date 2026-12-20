# 屹安资产 · Yian Assets

[![最新版本](https://img.shields.io/github/v/release/jitwxs/yian-assets)](https://github.com/jitwxs/yian-assets/releases/latest)
[![GitHub 星标](https://img.shields.io/github/stars/jitwxs/yian-assets)](https://github.com/jitwxs/yian-assets/stargazers)
[![下载量](https://img.shields.io/github/downloads/jitwxs/yian-assets/total)](https://github.com/jitwxs/yian-assets/releases)
[![构建检查](https://github.com/jitwxs/yian-assets/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/jitwxs/yian-assets/actions/workflows/check.yml)

一款本地优先的桌面资产账本。按期记录各账户持仓，观察净资产变化、资产配置和目标进度，无需注册账号。

[English](README.md) · [产品文档](docs/product.zh-CN.md)

![v1.1.0 演示数据展示总览、持仓、行情、记录、礼金、现金流与备份](docs/images/demo.gif)

## 主要功能

- 按账户和币种记录各期持仓快照。
- 查看净资产、行情、股息与资产配置。
- 分析走势、收益、风险、历史配置和定期回顾。
- 管理攒钱目标、物品和负债（信用卡、贷款，以及订阅、房租等定期支出），记录礼金往来。
- 预测未来 30 天、90 天、半年或一年的现金流。
- 预览结单并导出 PDF，支持完整 JSON 备份导入导出，以及本地目录和 WebDAV 云端每日自动备份。
- 使用隐私模式隐藏金额，通过命令面板快速导航。

基于 Rust 和 [gpui-kit](https://gpui-kit.com) 构建，支持 macOS、Windows 和 Linux，界面提供英文、简体中文和繁体中文。

## 从 v1.0.0 升级

v1.1.0 采用数据库结构 v10。首次打开旧库时，应用会在数据目录保留旧库副本并创建空库，旧版 JSON 备份也无法直接导入。升级前请保留旧版程序及原始数据，历史数据需要转换为新结构后再导入。详见 [v1.1.0 发布说明](docs/releases/v1.1.0.md)。

## 开始体验

安装支持 Rust 2024 edition 的较新稳定版 Rust，然后运行：

```sh
./scripts/build.sh
```

账本为空时，点击「演示数据」即可体验。演示账本只存在于内存中且为只读，不会写入本地账本。使用流程和截图见[产品文档](docs/product.zh-CN.md)。

## 构建与开发

```sh
./scripts/build.sh release  # 运行优化版本
./scripts/build.sh build    # 构建并打包到 dist/
./scripts/build.sh test     # 运行测试
./scripts/build.sh check    # 格式、lint 和测试
```

项目按账本、行情、估值、工具、存储、结单、海报和桌面界面划分 crate；界面翻译位于各 crate 的 `locales/*.yml`。

## 数据与隐私

账本、设置和行情缓存保存在本机 SQLite 中。行情查询会向行情提供方发送标的代码、日期或搜索关键词，不发送持仓数量和金额。应用启动时及在设置中手动检查时，会查询 GitHub Releases 获取更新信息，不发送账本数据。JSON 备份可能包含财务数据，请妥善保管。每日云端备份会向你指定的 HTTPS WebDAV 目录上传完整 JSON，应用密码保存在系统凭据库。详见[数据与隐私](docs/product.zh-CN.md#设置数据与隐私)。

### 指定构建目标

`./scripts/build.sh build` 默认构建当前主机。也可显式指定 Rust 目标，例如：

```sh
rustup target add aarch64-apple-darwin
./scripts/build.sh build --target aarch64-apple-darwin
./scripts/build.sh build --target x86_64-unknown-linux-gnu
```

构建三端应用包可在 GitHub 打开 **Actions → build desktop packages → Run workflow**。手动触发后，工作流分别在对应的 GitHub 托管运行器上构建 macOS ARM64、Windows x64 和 Linux x64，并在运行详情的 Artifacts 中提供下载，保留 7 天。这些是未正式签名的便携包（macOS 使用临时签名），不是安装程序；对外分发前应在目标系统验证。

准备发布时，修改并提交 workspace 版本，推送对应的正式版 tag（例如 `v0.1.1`）。三端构建全部成功后，工作流会创建含应用包与 `SHA256SUMS` 的 GitHub Release 草稿。发布草稿前，应检查更新说明、签名并在目标系统验证实际应用包。应用会检查已发布的正式版本并打开发布页面，安装更新仍需用户手动完成。校验和可检测文件损坏，但不能证明发布者身份。

产物位于 `dist/`，显式目标的文件名包含完整 target triple。交叉构建前需安装相应 Rust target、C/C++ 交叉编译器、链接器和目标系统的原生依赖及 sysroot，并按工具链配置 Cargo 和 pkg-config；脚本不会自动安装这些工具。尤其是 Windows MSVC 目标需要 Windows SDK 和 MSVC 工具链。macOS 应用打包需要 macOS 的 `codesign`。跨平台构建与运行尚未验证；建议在目标系统测试产物。
