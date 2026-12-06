use gpui_kit::{App, KeyBinding, actions};

actions!(
    workbench,
    [
        ShowOverview,
        ShowAssets,
        ShowAnalysis,
        ShowRecords,
        ShowSavings,
        ShowItems,
        ShowSubscriptions,
        ShowLiabilities,
        ShowQuotes,
        ShowSettings,
        TogglePrivacy,
        ImportBackup,
        ExportBackup,
        RefreshMarket,
        NewSnapshot,
        OpenPalette,
        SaveSnapshot,
        NextAccount,
        PreviousAccount,
        ConfirmAccount,
        CycleAppearance,
        Quit,
    ]
);

pub(crate) const CONTEXT: &str = "Workbench";

/// 带主修饰键的快捷键写法：macOS 是 ⌘（`cmd-`），Windows 和 Linux 是 Ctrl（`ctrl-`）。
///
/// GPUI 的 `cmd` 在 Windows 和 Linux 上指 Win / Super 键，所以要自己按平台选择。
/// 例如 `shortcut!("2")` 得到 `cmd-2` 或 `ctrl-2`。
#[macro_export]
macro_rules! shortcut {
    ($keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $keys)
        } else {
            concat!("ctrl-", $keys)
        }
    };
}

pub(crate) fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(crate::shortcut!("1"), ShowOverview, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("2"), ShowAssets, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("3"), ShowQuotes, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("4"), ShowAnalysis, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("5"), ShowRecords, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("6"), ShowSavings, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("7"), ShowItems, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("8"), ShowSubscriptions, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("9"), ShowLiabilities, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!(","), ShowSettings, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("shift-h"), TogglePrivacy, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("shift-i"), ImportBackup, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("shift-e"), ExportBackup, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("r"), RefreshMarket, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("n"), NewSnapshot, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("k"), OpenPalette, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("s"), SaveSnapshot, Some(CONTEXT)),
        KeyBinding::new("enter", ConfirmAccount, Some("RecordEditor")),
        KeyBinding::new(crate::shortcut!("down"), NextAccount, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("up"), PreviousAccount, Some(CONTEXT)),
        KeyBinding::new(crate::shortcut!("q"), Quit, None),
    ]);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}
