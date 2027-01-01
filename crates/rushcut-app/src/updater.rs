//! Finds, downloads and installs new versions of the installed app.
//!
//! Releases come from GitHub. A download is installed when RushCut closes, or right away with
//! "Restart to update". Copies that were not installed (`cargo run`) never update.

use chrono::{DateTime, Local};
use crossbeam_channel::{Receiver, TryRecvError};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use velopack::{sources, UpdateCheck, UpdateManager, VelopackAsset};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Folder to update from instead of GitHub. Set while building, to test updates locally.
const TEST_FEED: Option<&str> = option_env!("RUSHCUT_UPDATE_FEED");
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone)]
pub enum UpdateState {
    /// This copy was not installed.
    Unavailable,
    Idle,
    /// Looking for a new version, then downloading it.
    Working,
    UpToDate,
    Ready(Box<VelopackAsset>),
    Failed,
}

pub struct Updater {
    manager: Option<UpdateManager>,
    pub state: UpdateState,
    result: Option<Receiver<UpdateState>>,
    last_check: Option<Instant>,
    /// When the last check ended, to show.
    pub checked_at: DateTime<Local>,
    /// Start again after the update, with this project.
    restart: Option<Option<PathBuf>>,
    instance: Instance,
}

impl Updater {
    /// Never touches the network; for tests and until [`Self::start`].
    pub fn disabled() -> Self {
        Self {
            manager: None,
            state: UpdateState::Unavailable,
            result: None,
            last_check: None,
            checked_at: Local::now(),
            restart: None,
            instance: Instance::default(),
        }
    }

    pub fn start() -> Self {
        let manager = match TEST_FEED {
            Some(dir) => UpdateManager::new(sources::FileSource::new(dir), None, None),
            // The files of the latest release, not GitHub's API: that one only answers 60 times
            // an hour for a whole network.
            None => {
                let url = format!("{REPOSITORY}/releases/latest/download");
                UpdateManager::new(sources::HttpSource::new(url), None, None)
            }
        };
        let manager = manager
            .inspect_err(|e| tracing::info!("Updates are off, this copy is not installed: {e}"))
            .ok();
        Self {
            state: match manager {
                Some(_) => UpdateState::Idle,
                None => UpdateState::Unavailable,
            },
            manager,
            instance: Instance::register("RushCut.Running"),
            ..Self::disabled()
        }
    }

    /// Looks for a new version and downloads it in the background.
    pub fn check(&mut self, ctx: &egui::Context) {
        let Some(manager) = self.manager.clone().filter(|_| self.result.is_none()) else {
            return;
        };
        self.last_check = Some(Instant::now());
        self.state = UpdateState::Working;
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.result = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let state = download_latest(&manager).unwrap_or_else(|e| {
                tracing::warn!("Update failed: {e}");
                UpdateState::Failed
            });
            let _ = tx.send(state);
            ctx.request_repaint();
        });
    }

    /// Call every frame. Returns the version that has just become ready to install.
    pub fn poll(&mut self, ctx: &egui::Context, automatic: bool) -> Option<String> {
        if let Some(rx) = &self.result {
            self.state = match rx.try_recv() {
                Ok(state) => state,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => UpdateState::Failed,
            };
            self.result = None;
            self.checked_at = Local::now();
            return self.ready_version().map(str::to_owned);
        }
        if automatic && self.manager.is_some() && self.ready_version().is_none() {
            let wait = self
                .last_check
                .map_or(Duration::ZERO, |t| CHECK_EVERY.saturating_sub(t.elapsed()));
            if wait.is_zero() {
                self.check(ctx);
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        None
    }

    pub fn ready_version(&self) -> Option<&str> {
        match &self.state {
            UpdateState::Ready(asset) => Some(&asset.Version),
            _ => None,
        }
    }

    /// Installing closes every RushCut window, which would cut off a recording in another one.
    pub fn other_window_open(&mut self) -> bool {
        self.instance.others_running()
    }

    pub fn restart_with(&mut self, project: Option<PathBuf>) {
        self.restart = Some(project);
    }

    /// Call when the app closes: hands a downloaded update to the installer, which waits for
    /// this process to end.
    pub fn install_on_exit(&mut self, automatic: bool) {
        if !(automatic || self.restart.is_some()) || self.other_window_open() {
            return;
        }
        let (Some(manager), UpdateState::Ready(asset)) = (&self.manager, &self.state) else {
            return;
        };
        let restart = self.restart.is_some();
        let project = self.restart.take().flatten();
        if let Err(e) = manager.wait_exit_then_apply_updates(&**asset, !restart, restart, project) {
            tracing::error!("Could not start the update: {e}");
        }
    }
}

fn download_latest(manager: &UpdateManager) -> Result<UpdateState, velopack::Error> {
    Ok(match manager.check_for_updates()? {
        UpdateCheck::UpdateAvailable(update) => {
            manager.download_updates(&update, None)?;
            UpdateState::Ready(Box::new(update.TargetFullRelease))
        }
        UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty => UpdateState::UpToDate,
    })
}

/// Marks this process as a running RushCut with a named mutex, which exists as long as any
/// process holds it. The default one is not marked and sees no others.
#[derive(Default)]
struct Instance {
    name: Option<&'static str>,
    #[cfg(windows)]
    held: Option<windows::core::Owned<windows::Win32::Foundation::HANDLE>>,
}

impl Instance {
    fn register(name: &'static str) -> Self {
        let mut instance = Self {
            name: Some(name),
            ..Self::default()
        };
        instance.others_running();
        instance
    }

    /// Lets go of the mutex and takes it again: if it still existed, another process has it.
    #[cfg(windows)]
    fn others_running(&mut self) -> bool {
        use windows::core::{Owned, HSTRING};
        use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;

        let Some(name) = self.name else { return false };
        self.held = None;
        unsafe {
            let handle = CreateMutexW(None, false, &HSTRING::from(name));
            let others = GetLastError() == ERROR_ALREADY_EXISTS;
            self.held = handle.ok().map(|h| Owned::new(h));
            others
        }
    }

    #[cfg(not(windows))]
    fn others_running(&mut self) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn notices_other_running_copies() {
        let name = "RushCut.Test.Running";
        let mut first = Instance::register(name);
        assert!(!first.others_running());
        let second = Instance::register(name);
        assert!(first.others_running());
        drop(second);
        assert!(!first.others_running());
    }
}
