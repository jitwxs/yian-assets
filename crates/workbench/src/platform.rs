//! 平台能力边界：各平台不一样的东西放在这里，其余代码只依赖这里的接口。

use std::sync::Arc;

use gpui_kit::{App, Global};

/// 显示金额前的身份验证（Touch ID、Windows Hello 等）。
///
/// 验证只控制「显示金额」，不加密数据。
pub trait Authenticator: Send + Sync {
    /// 这台机器能不能验证。不能就不在设置里提供这个选项。
    fn available(&self) -> bool;

    /// 阻塞地验证，通过返回 `true`。`reason` 会显示在系统的验证框里。会在后台线程调用。
    fn verify(&self, reason: &str) -> bool;
}

/// 没有验证能力的平台（目前所有平台的默认值，Linux 也永远是这样）。
struct Unavailable;

impl Authenticator for Unavailable {
    fn available(&self) -> bool {
        false
    }

    fn verify(&self, _: &str) -> bool {
        false
    }
}

struct GlobalAuthenticator(Arc<dyn Authenticator>);

impl Global for GlobalAuthenticator {}

/// 安装本平台的验证实现。不调用就表示没有验证能力。
pub fn set_authenticator(cx: &mut App, authenticator: Arc<dyn Authenticator>) {
    cx.set_global(GlobalAuthenticator(authenticator));
}

pub(crate) fn authenticator(cx: &App) -> Arc<dyn Authenticator> {
    cx.try_global::<GlobalAuthenticator>()
        .map(|global| global.0.clone())
        .unwrap_or_else(|| Arc::new(Unavailable))
}
