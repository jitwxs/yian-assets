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
