#[cfg(windows)]
use space_browser_updater::windows::{Installed, Pending};
use space_browser_updater::{Channel, GitHub};
use std::{
    sync::mpsc::{self, Receiver},
    time::Duration,
};
pub fn build_channel() -> Channel {
    if option_env!("SPACE_BROWSER_UPDATE_CHANNEL") == Some("developer-preview") {
        Channel::DeveloperPreview
    } else {
        // An unset or unrecognized build channel must never opt stable users into previews.
        Channel::Stable
    }
}
pub fn channel_name() -> &'static str {
    match build_channel() {
        Channel::Stable => "stable",
        Channel::DeveloperPreview => "developer-preview",
    }
}
#[cfg(windows)]
enum Event {
    Available(Installed),
    Pending(Pending),
    Done,
    Failed,
}
pub struct UpdateController {
    #[cfg(windows)]
    receiver: Option<Receiver<Event>>,
    #[cfg(windows)]
    installed: Option<Installed>,
    #[cfg(windows)]
    pending: Option<Pending>,
    #[cfg(windows)]
    approved: bool,
    #[cfg(windows)]
    active: bool,
    #[cfg(windows)]
    version: semver::Version,
}
impl UpdateController {
    pub fn start(smoke: bool) -> Self {
        #[cfg(windows)]
        {
            let version =
                semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("package version");
            let mut x = Self {
                receiver: None,
                installed: None,
                pending: None,
                approved: false,
                active: false,
                version,
            };
            if !smoke {
                x.check();
            }
            x
        }
        #[cfg(not(windows))]
        {
            let _ = smoke;
            Self {}
        }
    }
    #[cfg(windows)]
    fn check(&mut self) {
        if self.active {
            return;
        }
        let version = self.version.clone();
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        self.active = true;
        let _ = std::thread::Builder::new()
            .name("space-browser-update".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                let Ok(installed) = Installed::detect(&version) else {
                    let _ = tx.send(Event::Done);
                    return;
                };
                if tx.send(Event::Available(installed.clone())).is_err() {
                    return;
                }
                if !installed.enabled() {
                    let _ = tx.send(Event::Done);
                    return;
                }
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    let _ = tx.send(Event::Failed);
                    return;
                };
                let task = async {
                    let gh = GitHub::new()?;
                    // The preview/stable distinction is fixed by the build channel, not release-provided text.
                    let channel = build_channel();
                    let Some(release) = gh
                        .check(&version, channel, installed.skipped().as_ref())
                        .await?
                    else {
                        return Ok::<_, space_browser_updater::Error>(None);
                    };
                    let bytes = gh
                        .download_verified_bytes(&release, &version, channel)
                        .await?;
                    if !installed.enabled()
                        || installed.skipped().as_ref() == Some(&release.version)
                    {
                        return Ok(None);
                    }
                    Ok(Some(installed.stage(release, &bytes)?))
                };
                let event = match rt.block_on(task) {
                    Ok(Some(p)) => Event::Pending(p),
                    Ok(None) => Event::Done,
                    Err(_) => Event::Failed,
                };
                if let Err(mpsc::SendError(Event::Pending(p))) = tx.send(event) {
                    p.discard();
                }
            });
    }
    pub fn tick(&mut self) -> Option<String> {
        #[cfg(windows)]
        {
            let mut message = None;
            if let Some(rx) = &self.receiver {
                while let Ok(event) = rx.try_recv() {
                    match event {
                        Event::Available(i) => {
                            self.installed = Some(i);
                        }
                        Event::Pending(p) => {
                            let v = p.release.version.to_string();
                            self.pending = Some(p);
                            self.active = false;
                            message = Some(format!("Update {v} ready â€” Ctrl+Shift+U"));
                        }
                        Event::Done | Event::Failed => self.active = false,
                    }
                }
            }
            message
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
    pub fn active(&self) -> bool {
        #[cfg(windows)]
        {
            self.active
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
    pub fn settings(&mut self) -> Option<String> {
        #[cfg(windows)]
        {
            let Some(i) = self.installed.as_ref() else {
                return Some("Automatic updates require the installed, signed Windows app.".into());
            };
            if let Some(p) = self.pending.as_ref() {
                let v = p.release.version.clone();
                match space_browser_updater::windows::ask(&format!(
                    "Space Browser {v} is ready and signature-verified.\n\nYes: install on next clean close and restart.\nNo: skip this version.\nCancel: decide later."
                )) {
                    6 => {
                        self.approved = true;
                        return Some(format!("Update {v} will install on close."));
                    }
                    7 => {
                        let _ = i.skip(&v);
                    }
                    2 => {
                        return Some("Update postponed; settings remain enabled.".into());
                    }
                    _ => return None,
                }
                if let Some(p) = self.pending.take() {
                    p.discard();
                }
                self.approved = false;
                return Some("Pending update dismissed.".into());
            }
            let enabled = i.enabled();
            let question = if enabled {
                "Automatic updates are enabled. Turn them off?\nYes: disable. No: keep enabled. Cancel: close."
            } else {
                "Automatic updates are disabled. Turn them on?\nYes: enable and check. No: keep disabled. Cancel: close."
            };
            if space_browser_updater::windows::ask(question) == 6 && i.set_enabled(!enabled).is_ok()
            {
                if !enabled {
                    self.check();
                }
                return Some(
                    if enabled {
                        "Automatic updates disabled."
                    } else {
                        "Automatic updates enabled."
                    }
                    .into(),
                );
            }
            if enabled && !self.active {
                self.check();
            }
            None
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
    pub fn close(&mut self) {
        #[cfg(windows)]
        {
            if self.pending.is_some() && !self.approved {
                let _ = self.settings();
            }
        }
    }
    pub fn finish(mut self) {
        #[cfg(windows)]
        {
            if self.approved {
                if let Some(p) = self.pending.take() {
                    if let Err(e) = p.launch_after_exit(&self.version) {
                        space_browser_updater::windows::notice(&format!(
                            "Update was not applied: {e}. Your existing installation remains."
                        ));
                    }
                }
            } else if let Some(p) = self.pending.take() {
                p.discard();
            }
        }
    }
}
