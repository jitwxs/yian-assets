use std::time::Duration;

use gpui_kit::{AppContext as _, Context};
use semver::Version;
use serde::Deserialize;

use crate::shell::Shell;

const RELEASES_URL: &str = "https://github.com/jitwxs/yian-assets/releases";
const API_URL: &str = "https://api.github.com/repos/jitwxs/yian-assets/releases/latest";

#[derive(Clone, Debug)]
pub(crate) enum UpdateStatus {
    Idle,
    Checking,
    Current,
    Available {
        version: String,
        notes: String,
        url: String,
        supported: bool,
    },
    Failed,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn asset_name(version: &Version) -> Option<String> {
    let suffix = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-arm64.tar.gz",
        ("windows", "x86_64") => "windows-x86_64.zip",
        ("linux", "x86_64") => "linux-x86_64.tar.gz",
        _ => return None,
    };
    Some(format!("yian-assets-{version}-{suffix}"))
}

fn parse_release(body: &str, current: &str) -> Result<UpdateStatus, ()> {
    let release: Release = serde_json::from_str(body).map_err(|_| ())?;
    let tag = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);
    let version = Version::parse(tag).map_err(|_| ())?;
    let current = Version::parse(current).map_err(|_| ())?;
    if !version.pre.is_empty() || version <= current {
        return Ok(UpdateStatus::Current);
    }
    // The version has been parsed as SemVer; only permit canonical v-prefixed tags.
    if release.tag_name != format!("v{version}") {
        return Err(());
    }
    let supported = asset_name(&version)
        .is_some_and(|name| release.assets.iter().any(|asset| asset.name == name));
    let notes = release
        .body
        .unwrap_or_default()
        .chars()
        .take(1500)
        .collect();
    Ok(UpdateStatus::Available {
        version: version.to_string(),
        notes,
        url: format!("{RELEASES_URL}/tag/v{version}"),
        supported,
    })
}

fn check() -> Result<UpdateStatus, ()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let mut response = match agent
        .get(API_URL)
        .header("User-Agent", "Yian-Assets")
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(UpdateStatus::Current),
        Err(_) => return Err(()),
    };
    let body = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .map_err(|_| ())?;
    parse_release(&body, env!("CARGO_PKG_VERSION"))
}

impl Shell {
    pub(crate) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.update_task.is_some() {
            return;
        }
        self.update_status = UpdateStatus::Checking;
        cx.notify();
        self.update_task = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { check() }).await;
            this.update(cx, |this, cx| {
                this.update_status = result.unwrap_or(UpdateStatus::Failed);
                this.update_task = None;
                cx.notify();
            })
            .ok();
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_requires_newer_stable_version_and_exact_asset() {
        let expected = asset_name(&Version::parse("0.2.0").unwrap());
        let name = expected.as_deref().unwrap_or("unsupported-target");
        let json =
            format!(r#"{{"tag_name":"v0.2.0","body":"Notes","assets":[{{"name":"{name}"}}]}}"#);
        match parse_release(&json, "0.1.0") {
            Ok(UpdateStatus::Available { supported, .. }) => {
                assert_eq!(supported, expected.is_some())
            }
            other => panic!("expected available release: {other:?}"),
        }
        assert!(matches!(
            parse_release(&json, "0.2.0"),
            Ok(UpdateStatus::Current)
        ));
        assert!(matches!(
            parse_release(r#"{"tag_name":"v0.3.0","assets":[]}"#, "0.1.0"),
            Ok(UpdateStatus::Available {
                supported: false,
                ..
            })
        ));
        assert!(parse_release(r#"{"tag_name":"../../bad"}"#, "0.1.0").is_err());
    }
}
