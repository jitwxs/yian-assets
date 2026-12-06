# 屹安资产 · Yian Assets

一款本地优先的桌面资产账本。按期记录各账户持仓，观察净资产变化、资产配置和目标进度，无需注册账号。

[English](README.md) · [产品文档](docs/product.zh-CN.md)

![使用演示数据的资产总览](docs/images/overview.png)

## 主要功能

- 按账户和币种记录各期持仓快照。
- 查看净资产、行情、股息与资产配置。
- 分析走势、收益、风险、历史配置和定期回顾。
- 管理攒钱目标、物品、订阅和负债。
- 预览结单并导出 PDF，通过 JSON 备份导入和导出数据。
- 使用隐私模式隐藏金额，通过命令面板快速导航。

基于 Rust 和 [gpui-kit](https://gpui-kit.com) 构建，支持 macOS、Windows 和 Linux，界面提供英文、简体中文和繁体中文。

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

账本、设置和行情缓存保存在本机 SQLite 中。行情查询会向行情提供方发送标的代码、日期或搜索关键词，不发送持仓数量和金额。JSON 备份可能包含财务数据，请妥善保管。详见[数据与隐私](docs/product.zh-CN.md#设置数据与隐私)。

### 指定构建目标

`./scripts/build.sh build` 默认构建当前主机。也可显式指定 Rust 目标，例如：

```sh
rustup target add aarch64-apple-darwin
./scripts/build.sh build --target aarch64-apple-darwin
./scripts/build.sh build --target x86_64-pc-windows-gnu
./scripts/build.sh build --target x86_64-unknown-linux-gnu
./scripts/build.sh build --target all
```

在 macOS 上，`all` 依次构建当前 Mac 架构的 macOS、Windows x86_64 GNU 和 Linux x86_64 GNU 包。构建前会检查三个 Rust 目标是否已安装，任一构建失败即停止。Apple Silicon 可通过 `rustup target add aarch64-apple-darwin x86_64-pc-windows-gnu x86_64-unknown-linux-gnu` 安装目标；Intel Mac 将第一个目标换成 `x86_64-apple-darwin`。

产物位于 `dist/`，显式目标的文件名包含完整 target triple。交叉构建前需安装相应 Rust target、C/C++ 交叉编译器、链接器和目标系统的原生依赖及 sysroot，并按工具链配置 Cargo 和 pkg-config；脚本不会自动安装这些工具。尤其是 Windows MSVC 目标需要 Windows SDK 和 MSVC 工具链。macOS 应用打包需要 macOS 的 `codesign`。跨平台构建与运行尚未验证；建议在目标系统测试产物。
