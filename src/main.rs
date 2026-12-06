fn main() {
    gpui_kit::application()
        .with_assets(workbench::Assets)
        .run(|cx| {
            // 应用的翻译要在组件初始化之前接上。
            workbench::register_translations();
            gpui_kit::init(cx);
            workbench::launch(cx);
        });
}
