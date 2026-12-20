//! Daily destinations belong to this installation and are never imported with a ledger.
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Local, NaiveDate};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Styled as _, Subscription, Task,
    TestSupportExt as _, Window, div, prelude::FluentBuilder as _,
};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use url::Url;
use uuid::Uuid;

use crate::{settings::setting_row, shell::Shell};

pub(crate) struct ConfigPath(pub Option<PathBuf>);
impl Global for ConfigPath {}

#[derive(Clone, Serialize, Deserialize)]
struct Config {
    device: Uuid,
    #[serde(default)]
    local_paused: bool,
    #[serde(default)]
    remote_paused: bool,
    folder: Option<PathBuf>,
    remote: Option<Remote>,
    local_date: Option<NaiveDate>,
    remote_date: Option<NaiveDate>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            device: Uuid::new_v4(),
            local_paused: false,
            remote_paused: false,
            folder: None,
            remote: None,
            local_date: None,
            remote_date: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Remote {
    directory: String,
    credential_id: Uuid,
}

impl Remote {
    fn key(&self) -> String {
        format!("app.yian.assets/webdav/{}", self.credential_id)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Target {
    Local,
    Remote,
}

#[derive(Default)]
struct Status {
    busy: bool,
    error: Option<String>,
}

pub(crate) struct DailyBackup {
    config: Config,
    path: Option<PathBuf>,
    load_error: Option<String>,
    local: Status,
    remote: Status,
}

impl DailyBackup {
    pub(crate) fn load(cx: &App) -> Self {
        let path = cx.try_global::<ConfigPath>().and_then(|p| p.0.clone());
        let result = path
            .as_ref()
            .map_or(Ok(Config::default()), |p| match std::fs::read(p) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
                Err(e) => Err(e),
            });
        let load_error = result.as_ref().err().map(ToString::to_string);
        Self {
            config: result.unwrap_or_default(),
            path,
            load_error,
            local: Status::default(),
            remote: Status::default(),
        }
    }

    fn update(&mut self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut config = self.config.clone();
        change(&mut config);
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| t!("error.no_data_dir").to_string())?;
        let mut temp = NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut temp, &config).map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        temp.persist(path).map_err(|e| e.to_string())?;
        self.config = config;
        self.load_error = None;
        Ok(())
    }

    fn status(&mut self, target: Target) -> &mut Status {
        match target {
            Target::Local => &mut self.local,
            Target::Remote => &mut self.remote,
        }
    }
}

fn write_local(dir: &Path, name: &str, json: &[u8]) -> io::Result<()> {
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(json)?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(dir.join(name)) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists && dir.join(name).is_file() => {
            Ok(())
        }
        Err(e) => Err(e.error),
    }
}

fn directory_url(input: &str) -> Result<Url, String> {
    let invalid = || t!("backup.invalid_url").to_string();
    let url = Url::parse(input.trim()).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    Ok(url)
}

fn upload(
    remote: Remote,
    name: &str,
    username: String,
    password: Vec<u8>,
    json: &[u8],
) -> Result<(), String> {
    let mut url = directory_url(&remote.directory)?;
    url.path_segments_mut().unwrap().pop_if_empty().push(name);
    put_backup(url, username, password, json)
}

fn put_backup(url: Url, username: String, password: Vec<u8>, json: &[u8]) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into();
    let response = agent
        .put(url.as_str())
        .header("Authorization", basic_auth(&username, &password))
        .header("Content-Type", "application/json")
        .header("If-None-Match", "*")
        .send(json);
    match response {
        Ok(r) if r.status().is_success() => Ok(()),
        // A previous run already committed this installation's daily file.
        Err(ureq::Error::StatusCode(412)) => Ok(()),
        Ok(r) => Err(format!("HTTP {}", r.status())),
        Err(e) => Err(e.to_string()),
    }
}

fn basic_auth(user: &str, password: &[u8]) -> String {
    let mut bytes = user.as_bytes().to_vec();
    bytes.push(b':');
    bytes.extend_from_slice(password);
    format!("Basic {}", STANDARD.encode(bytes))
}

fn test_connection(mut url: Url, user: String, password: Vec<u8>) -> Result<(), String> {
    // WebDAV collection URLs conventionally end in a slash. Do not follow redirects with credentials.
    url.path_segments_mut()
        .map_err(|_| t!("backup.invalid_url").to_string())?
        .pop_if_empty()
        .push("");
    let request = ureq::http::Request::builder()
        .method("PROPFIND")
        .uri(url.as_str())
        .header("Authorization", basic_auth(&user, &password))
        .header("Depth", "0")
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(r#"<propfind xmlns="DAV:"><prop><resourcetype/></prop></propfind>"#)
        .map_err(|e| e.to_string())?;
    let mut response = ureq::Agent::config_builder()
        .max_redirects(0)
        .allow_non_standard_methods(true)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent()
        .run(request)
        .map_err(|e| e.to_string())?;
    if response.status().as_u16() != 207 {
        return Err(format!("HTTP {}", response.status()));
    }
    let xml = response
        .body_mut()
        .with_config()
        .limit(128 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let invalid = || t!("backup.test_not_folder").to_string();
    let doc = roxmltree::Document::parse(&xml).map_err(|_| invalid())?;
    let root = doc.root_element();
    let collection = root.has_tag_name(("DAV:", "multistatus"))
        && root
            .children()
            .filter(|n| n.has_tag_name(("DAV:", "response")))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name(("DAV:", "propstat")))
            .any(|n| {
                n.children().any(|c| {
                    c.has_tag_name(("DAV:", "status"))
                        && c.text().and_then(|s| s.split_whitespace().nth(1)) == Some("200")
                }) && n
                    .children()
                    .filter(|c| c.has_tag_name(("DAV:", "prop")))
                    .flat_map(|c| c.children())
                    .filter(|c| c.has_tag_name(("DAV:", "resourcetype")))
                    .flat_map(|c| c.children())
                    .any(|c| c.has_tag_name(("DAV:", "collection")))
            });
    collection.then_some(()).ok_or_else(invalid)
}

enum FormCredentials {
    Saved(String),
    Entered(String, String),
}

struct WebDavForm {
    shell: Entity<Shell>,
    directory: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    saved: Option<Remote>,
    revision: u64,
    testing: bool,
    feedback: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl WebDavForm {
    fn inputs(&self, cx: &App) -> Result<(Url, FormCredentials), String> {
        let url = directory_url(&self.directory.read(cx).value())?;
        let user = self.user.read(cx).value().trim().to_owned();
        let password = self.password.read(cx).value();
        if user.is_empty()
            && password.is_empty()
            && let Some(saved) = &self.saved
            && directory_url(&saved.directory).ok().as_ref() == Some(&url)
        {
            return Ok((url, FormCredentials::Saved(saved.key())));
        }
        if user.is_empty() || user.contains(':') || password.is_empty() {
            return Err(t!("backup.missing_password").to_string());
        }
        Ok((url, FormCredentials::Entered(user, password.to_string())))
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.inputs(cx) {
            Ok((url, FormCredentials::Entered(user, password))) => {
                self.shell
                    .update(cx, |shell, cx| shell.save_remote(url, user, &password, cx));
                window.close_dialog(cx);
            }
            Ok((_, FormCredentials::Saved(_))) => window.close_dialog(cx),
            Err(error) => {
                self.feedback = Some(error);
                cx.notify();
            }
        }
    }

    fn test(&mut self, cx: &mut Context<Self>) {
        if self.testing {
            return;
        }
        let (url, credentials) = match self.inputs(cx) {
            Ok(inputs) => inputs,
            Err(error) => {
                self.feedback = Some(error);
                cx.notify();
                return;
            }
        };
        let credentials = match credentials {
            FormCredentials::Saved(key) => cx.read_credentials(&key),
            FormCredentials::Entered(user, pass) => {
                Task::ready(Ok(Some((user, pass.into_bytes()))))
            }
        };
        let revision = self.revision;
        self.testing = true;
        self.feedback = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = match credentials.await {
                Ok(Some((user, password))) => {
                    cx.background_spawn(async move { test_connection(url, user, password) })
                        .await
                }
                Ok(None) => Err(t!("backup.missing_password").to_string()),
                Err(error) => Err(error.to_string()),
            };
            this.update(cx, |form, cx| {
                form.testing = false;
                if revision == form.revision {
                    form.feedback = Some(match result {
                        Ok(()) => t!("backup.test_ok").to_string(),
                        Err(error) => t!("backup.test_failed", reason = error).to_string(),
                    });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for WebDavForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(t!("backup.webdav_hint"))
            .child(Input::new(&self.directory))
            .child(Input::new(&self.user))
            .child(Input::new(&self.password))
            .when(self.saved.is_some(), |v| {
                v.child(div().text_xs().child(t!("backup.test_saved_hint")))
            })
            .when_some(self.feedback.clone(), |v, text| {
                v.child(
                    div()
                        .id("webdav-feedback")
                        .test_support()
                        .text_sm()
                        .child(text),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("test-webdav")
                            .disabled(self.testing)
                            .label(if self.testing {
                                t!("backup.testing")
                            } else {
                                t!("backup.test")
                            })
                            .on_click(cx.listener(|s, _, _, cx| s.test(cx))),
                    )
                    .child(
                        Button::new("save-webdav")
                            .label(t!("common.save"))
                            .disabled(self.shell.read(cx).daily_backup.remote.busy)
                            .on_click(cx.listener(|s, _, window, cx| s.save(window, cx))),
                    ),
            )
    }
}

impl Shell {
    pub(crate) fn run_daily_backup(&mut self, cx: &mut Context<Self>) {
        self.run_due_backups(None, cx);
    }

    fn run_due_backups(&mut self, only: Option<Target>, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let state = &self.daily_backup;
        let config = &state.config;
        let local = config.folder.clone().filter(|_| {
            !config.local_paused
                && only != Some(Target::Remote)
                && !state.local.busy
                && config.local_date != Some(today)
        });
        let remote = config.remote.clone().filter(|_| {
            !config.remote_paused
                && only != Some(Target::Local)
                && !state.remote.busy
                && config.remote_date != Some(today)
        });
        if local.is_none() && remote.is_none() {
            return;
        }
        let name = format!("yian-{}-{today}.json", config.device);
        let json = match self.ledger.read(cx).export_full() {
            Ok(json) => std::sync::Arc::new(json),
            Err(e) => {
                if local.is_some() {
                    self.daily_backup.local.error = Some(e.clone());
                }
                if remote.is_some() {
                    self.daily_backup.remote.error = Some(e);
                }
                cx.notify();
                return;
            }
        };
        if let Some(dir) = local {
            self.daily_backup.local = Status {
                busy: true,
                error: None,
            };
            let (name, json) = (name.clone(), json.clone());
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        write_local(&dir, &name, json.as_bytes()).map_err(|e| e.to_string())
                    })
                    .await;
                this.update(cx, |s, cx| s.finish_daily(Target::Local, today, result, cx))
                    .ok();
            })
            .detach();
        }
        if let Some(remote) = remote {
            self.daily_backup.remote = Status {
                busy: true,
                error: None,
            };
            let credentials = cx.read_credentials(&remote.key());
            cx.spawn(async move |this, cx| {
                let result = match credentials.await {
                    Ok(Some((user, password))) => {
                        cx.background_spawn(async move {
                            upload(remote, &name, user, password, json.as_bytes())
                        })
                        .await
                    }
                    Ok(None) => Err(t!("backup.missing_password").to_string()),
                    Err(e) => Err(e.to_string()),
                };
                this.update(cx, |s, cx| {
                    s.finish_daily(Target::Remote, today, result, cx)
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn finish_daily(
        &mut self,
        target: Target,
        date: NaiveDate,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let result = result.and_then(|_| {
            self.daily_backup.update(|c| match target {
                Target::Local => c.local_date = Some(date),
                Target::Remote => c.remote_date = Some(date),
            })
        });
        *self.daily_backup.status(target) = Status {
            busy: false,
            error: result.err(),
        };
        if Local::now().date_naive() != date {
            self.run_daily_backup(cx);
        }
        cx.notify();
    }

    fn backup_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("backup.choose").into()),
        });
        self.daily_backup.local.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let selection = chosen.await;
            this.update(cx, |s, cx| {
                s.daily_backup.local.busy = false;
                match selection {
                    Ok(Ok(Some(paths))) => {
                        if let Some(dir) = paths.into_iter().next() {
                            s.daily_backup.local.error = s
                                .daily_backup
                                .update(|c| {
                                    if c.folder.as_ref() != Some(&dir) {
                                        c.local_date = None;
                                    }
                                    c.folder = Some(dir);
                                })
                                .err();
                        }
                    }
                    Ok(Err(e)) => s.daily_backup.local.error = Some(e.to_string()),
                    _ => {}
                }
                if s.daily_backup.local.error.is_none() {
                    s.run_due_backups(Some(Target::Local), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn configure_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .daily_backup
            .config
            .remote
            .as_ref()
            .map(|r| r.directory.clone())
            .unwrap_or_default();
        let directory = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current)
                .placeholder(t!("backup.url"))
        });
        let user = cx.new(|cx| InputState::new(window, cx).placeholder(t!("backup.user")));
        let pass = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t!("backup.password"))
        });
        let shell = cx.entity();
        let saved = self.daily_backup.config.remote.clone();
        let form = cx.new(|cx: &mut Context<WebDavForm>| {
            let subscriptions = [&directory, &user, &pass]
                .into_iter()
                .map(|input| {
                    cx.subscribe(input, |form, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            form.revision += 1;
                            form.feedback = None;
                            cx.notify();
                        }
                    })
                })
                .collect();
            WebDavForm {
                shell,
                directory,
                user,
                password: pass,
                saved,
                revision: 0,
                testing: false,
                feedback: None,
                _subscriptions: subscriptions,
            }
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title(t!("backup.remote")).child(form.clone())
        });
    }

    fn save_remote(
        &mut self,
        directory: Url,
        user: String,
        password: &str,
        cx: &mut Context<Self>,
    ) {
        let remote = Remote {
            directory: directory.into(),
            credential_id: Uuid::new_v4(),
        };
        let save = cx.write_credentials(&remote.key(), &user, password.as_bytes());
        self.daily_backup.remote.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let saved = save.await.map_err(|e| e.to_string());
            this.update(cx, |s, cx| {
                let old = s.daily_backup.config.remote.clone();
                let mut cleanup = None;
                let result = saved.and_then(|_| {
                    let result = s.daily_backup.update(|c| {
                        c.remote = Some(remote.clone());
                        c.remote_date = None;
                    });
                    cleanup = if result.is_ok() { old } else { Some(remote) };
                    result
                });
                if let Some(r) = cleanup {
                    cx.delete_credentials(&r.key()).detach();
                }
                s.daily_backup.remote = Status {
                    busy: false,
                    error: result.err(),
                };
                if s.daily_backup.remote.error.is_none() {
                    s.run_due_backups(Some(Target::Remote), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_backup_paused(&mut self, target: Target, paused: bool, cx: &mut Context<Self>) {
        let result = self.daily_backup.update(|config| match target {
            Target::Local => config.local_paused = paused,
            Target::Remote => config.remote_paused = paused,
        });
        self.daily_backup.status(target).error = result.err();
        if !paused && self.daily_backup.status(target).error.is_none() {
            self.run_due_backups(Some(target), cx);
        }
        cx.notify();
    }

    fn disable_backup(&mut self, target: Target, cx: &mut Context<Self>) {
        let old = self.daily_backup.config.remote.clone();
        let result = self.daily_backup.update(|c| match target {
            Target::Local => {
                c.local_paused = false;
                c.folder = None;
                c.local_date = None;
            }
            Target::Remote => {
                c.remote_paused = false;
                c.remote = None;
                c.remote_date = None;
            }
        });
        if target == Target::Remote
            && result.is_ok()
            && let Some(r) = old
        {
            cx.delete_credentials(&r.key()).detach();
        }
        self.daily_backup.status(target).error = result.err();
        cx.notify();
    }

    pub(crate) fn backup_settings(&self, target: Target, cx: &mut Context<Self>) -> Vec<Div> {
        let state = &self.daily_backup;
        let config = &state.config;
        let mut rows = Vec::new();
        if target == Target::Local
            && let Some(e) = &state.load_error
        {
            rows.push(div().child(e.clone()));
        }
        let (title, button, id, location, date, status) = match target {
            Target::Local => (
                t!("backup.local"),
                t!("backup.choose"),
                "backup-folder",
                config.folder.as_ref().map(|p| p.display().to_string()),
                config.local_date,
                &state.local,
            ),
            Target::Remote => (
                t!("backup.remote"),
                t!("backup.configure"),
                "backup-webdav",
                config.remote.as_ref().map(|r| r.directory.clone()),
                config.remote_date,
                &state.remote,
            ),
        };
        let shell = cx.entity();
        let disable = shell.clone();
        let mut row = h_flex().gap_2().child(
            Button::new(id)
                .label(button)
                .disabled(status.busy)
                .on_click(move |_, window, cx| {
                    shell.update(cx, |s, cx| match target {
                        Target::Local => s.backup_folder(cx),
                        Target::Remote => s.configure_remote(window, cx),
                    })
                }),
        );
        if location.is_some() {
            row = row.child(
                Button::new(format!("{id}-disable"))
                    .label(t!("backup.disable"))
                    .disabled(status.busy)
                    .on_click(move |_, _, cx| {
                        disable.update(cx, |s, cx| s.disable_backup(target, cx))
                    }),
            );
        }
        rows.push(setting_row(title).child(row));
        let paused = match target {
            Target::Local => config.local_paused,
            Target::Remote => config.remote_paused,
        };
        let configured = location.is_some();
        let toggle = cx.entity();
        rows.push(
            setting_row(t!("backup.automatic")).child(
                Switch::new(format!("{id}-auto"))
                    .checked(configured && !paused)
                    .disabled(!configured || status.busy)
                    .on_click(move |on, _, cx| {
                        toggle.update(cx, |s, cx| s.set_backup_paused(target, !*on, cx))
                    }),
            ),
        );
        if let Some(location) = location {
            rows.push(div().text_xs().child(location).when_some(date, |r, d| {
                r.child(div().child(t!("backup.last", date = d)))
            }));
        }
        if status.busy {
            rows.push(div().text_xs().child(t!("backup.working")));
        }
        if let Some(e) = &status.error {
            let shell = cx.entity();
            rows.push(
                setting_row(e.clone()).when(!status.busy && configured && !paused, |r| {
                    r.child(
                        Button::new(format!("{id}-retry"))
                            .label(t!("backup.retry"))
                            .on_click(move |_, _, cx| {
                                shell.update(cx, |s, cx| s.run_due_backups(Some(target), cx))
                            }),
                    )
                }),
            );
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};

    #[test]
    fn webdav_only_accepts_https_directory_addresses() {
        assert!(directory_url("https://dav.example/dav/my%20folder/").is_ok());
        for invalid in [
            "http://dav.example/",
            "https://me:secret@dav.example/",
            "https://dav.example/?token=secret",
            "https://dav.example/#fragment",
        ] {
            assert!(directory_url(invalid).is_err());
        }
    }

    #[test]
    fn connection_probe_authenticates_and_requires_a_readable_collection() {
        let directory = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let file = directory.replace("<d:collection/>", "");
        let denied = directory.replace("200 OK", "403 Forbidden");
        for (status, body, success) in [
            ("207 Multi-Status", directory, true),
            ("207 Multi-Status", file.as_str(), false),
            ("207 Multi-Status", denied.as_str(), false),
            ("401 Unauthorized", "", false),
            ("200 OK", "<html/>", false),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!(
                "http://{}/my%20folder",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut input = BufReader::new(&stream);
                    let mut lines = Vec::new();
                    loop {
                        let mut line = String::new();
                        assert!(input.read_line(&mut line).unwrap() > 0);
                        if line == "\r\n" { break; }
                        lines.push(line);
                    }
                    assert_eq!(lines[0].trim(), "PROPFIND /my%20folder/ HTTP/1.1");
                    let headers = lines.join("").to_ascii_lowercase();
                    assert!(headers.contains("depth: 0"));
                    assert!(headers.contains(&format!("authorization: {}",basic_auth("u",b"p")).to_ascii_lowercase()));
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                });
                assert_eq!(
                    test_connection(url, "u".to_owned(), b"p".to_vec()).is_ok(),
                    success
                );
            });
        }
    }

    #[test]
    fn webdav_sends_a_conditional_put_and_reports_server_failures() {
        for (status, success) in [
            ("201 Created", true),
            ("412 Precondition Failed", true),
            ("401 Unauthorized", false),
            ("507 Insufficient Storage", false),
            ("302 Found", false),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!(
                "http://{}/dav/today.json",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut input = BufReader::new(&stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    assert!(input.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                let mut body = [0u8; 2];
                input.read_exact(&mut body).unwrap();
                assert!(request.starts_with("PUT /dav/today.json HTTP/1.1"));
                let headers = request.to_ascii_lowercase();
                assert!(headers.contains("if-none-match: *"));
                assert!(request.contains(&format!("Basic {}", STANDARD.encode("test:secret"))));
                assert_eq!(&body, b"{}");
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                )
                .unwrap();
            });
            assert_eq!(
                put_backup(url, "test".into(), b"secret".to_vec(), b"{}").is_ok(),
                success
            );
            server.join().unwrap();
        }
    }

    #[gpui_kit::test]
    fn launch_writes_a_restorable_daily_file_and_retries_a_missing_folder(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("dest");
        let path = temp.path().join("config.json");
        let today = Local::now().date_naive();
        let config = Config {
            folder: Some(folder.clone()),
            local_date: today.pred_opt(),
            ..Default::default()
        };
        std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        let file = folder.join(format!("yian-{}-{today}.json", config.device));
        struct Offline;
        impl market::Fetcher for Offline {
            fn fetch(&self, _: &market::Need) -> Result<market::Series, market::FetchError> {
                Err(market::FetchError::Network("offline".into()))
            }
        }
        let shell = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init_with(
                cx,
                crate::Storage::in_memory(None),
                std::sync::Arc::new(Offline),
            );
            cx.set_global(ConfigPath(Some(path.clone())));
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
            })
            .unwrap()
            .1
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(shell.read(cx).daily_backup.local.error.is_some()));
        let read_config =
            || serde_json::from_slice::<Config>(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(read_config().local_date, today.pred_opt());
        cx.update(|cx| shell.update(cx, |s, cx| s.set_backup_paused(Target::Local, true, cx)));
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(read_config().folder.as_ref(), Some(&folder));
        assert!(read_config().local_paused);
        assert!(!read_config().remote_paused);
        cx.update(|cx| shell.update(cx, |s, cx| s.run_daily_backup(cx)));
        cx.run_until_parked();
        assert!(!file.exists());
        cx.update(|cx| shell.update(cx, |s, cx| s.set_backup_paused(Target::Local, false, cx)));
        cx.run_until_parked();
        let json = std::fs::read_to_string(&file).unwrap();
        store::Store::stage_full_json(&json).unwrap();
        assert_eq!(read_config().local_date, Some(today));
        // Restart on the same day; even a file moved away by the user is not recreated.
        std::fs::remove_file(&file).unwrap();
        cx.update(|cx| {
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
            })
            .unwrap();
        });
        cx.run_until_parked();
        assert!(!file.exists());
    }
}
