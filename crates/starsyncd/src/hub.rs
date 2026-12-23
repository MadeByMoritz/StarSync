// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! What the service knows, shared by its threads.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use starsync_core::identity::{Identity, Trusted};
use starsync_core::ipc::{Device, Known, Settings, State};
use starsync_core::link::Link;
use starsync_core::proto::{Frame, Message};

use crate::notes::Notes;

/// The package of the app on the phone.
pub const PACKAGE: &str = "de.madebymoritz.starsync";

pub struct Dev {
    pub state: Device,
    pub link: Option<Arc<Link>>,
    /// Number of the next file sent to the phone.
    pub next_transfer: u32,
    /// Whether a thread looks after this phone right now.
    pub served: bool,
    /// Direction and number of each entry of `state.transfers`.
    pub transfer_ids: Vec<(bool, u32)>,
}

pub struct Hub {
    pub identity: Identity,
    pub trusted: Mutex<Trusted>,
    pub devices: Mutex<BTreeMap<String, Dev>>,
    pub settings: Mutex<Settings>,
    watchers: Mutex<Vec<Sender<()>>>,
    pub notes: Option<Arc<Notes>>,
    pub adb: bool,
    /// Where files of the phone go.
    pub downloads: PathBuf,
    pub cache: PathBuf,
    settings_file: PathBuf,
    /// The app to put on phones that lack it.
    pub apk: Option<PathBuf>,
    /// Text that came from a phone last; it is not sent back.
    pub echo: Mutex<String>,
    /// What plays on the computer, as the phones were told last.
    pub playing: Mutex<crate::media::Now>,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

/// The download folder of the user as `user-dirs.dirs` names it.
fn downloads() -> PathBuf {
    let config = xdg("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs");
    let named = fs::read_to_string(config).ok().and_then(|text| {
        text.lines().find_map(|l| {
            let value = l
                .trim()
                .strip_prefix("XDG_DOWNLOAD_DIR=")?
                .trim_matches('"');
            let path = value.replace("$HOME", &home().to_string_lossy());
            path.starts_with('/').then(|| PathBuf::from(path))
        })
    });
    named
        .unwrap_or_else(|| home().join("Downloads"))
        .join("StarSync")
}

impl Hub {
    pub fn new() -> std::io::Result<Arc<Self>> {
        let state = xdg("XDG_STATE_HOME", ".local/state").join("starsync");
        let identity = Identity::load_or_create(&state)?;
        let trusted = Trusted::load(&state.join("phones.json"));
        let settings_file = xdg("XDG_CONFIG_HOME", ".config").join("starsync/settings.json");
        let settings = fs::read(&settings_file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let apk = std::env::var_os("STARSYNC_APK")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from("/usr/share/starsync/starsync.apk")))
            .filter(|p| p.is_file());
        Ok(Arc::new(Self {
            identity,
            trusted: Mutex::new(trusted),
            devices: Mutex::default(),
            settings: Mutex::new(settings),
            watchers: Mutex::default(),
            notes: Notes::connect(),
            adb: starsync_core::adb::available(),
            downloads: downloads(),
            cache: xdg("XDG_CACHE_HOME", ".cache").join("starsync"),
            settings_file,
            apk,
            echo: Mutex::default(),
            playing: Mutex::default(),
        }))
    }

    pub fn state(&self) -> State {
        State {
            adb: self.adb,
            devices: lock(&self.devices)
                .values()
                .map(|d| d.state.clone())
                .collect(),
            known: lock(&self.trusted)
                .all()
                .iter()
                .map(|(f, p)| Known {
                    fingerprint: f.clone(),
                    name: p.name.clone(),
                })
                .collect(),
            settings: *lock(&self.settings),
        }
    }

    pub fn watch(&self, tx: Sender<()>) {
        lock(&self.watchers).push(tx);
    }

    /// Tells everyone who follows the state that it is another one now.
    pub fn changed(&self) {
        lock(&self.watchers).retain(|w| w.send(()).is_ok());
    }

    /// Changes what is known about a phone, if it is still there.
    pub fn with(&self, serial: &str, change: impl FnOnce(&mut Dev)) {
        if let Some(d) = lock(&self.devices).get_mut(serial) {
            change(d);
        }
        self.changed();
    }

    pub fn link(&self, serial: &str) -> Option<Arc<Link>> {
        lock(&self.devices).get(serial).and_then(|d| d.link.clone())
    }

    /// The connection to a phone both sides trust.
    pub fn paired_link(&self, serial: &str) -> Option<Arc<Link>> {
        let devices = lock(&self.devices);
        let d = devices.get(serial)?;
        (d.state.wanted && d.state.offered)
            .then(|| d.link.clone())
            .flatten()
    }

    pub fn send(&self, serial: &str, message: Message) -> bool {
        self.paired_link(serial)
            .is_some_and(|l| l.send(&Frame::Message(message)).is_ok())
    }

    pub fn set(&self, name: &str, on: bool) -> bool {
        {
            let mut s = lock(&self.settings);
            match name {
                "notifications" => s.notifications = on,
                "clipboard" => s.clipboard = on,
                "files" => s.files = on,
                "media" => s.media = on,
                _ => return false,
            }
            if let Some(dir) = self.settings_file.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(
                &self.settings_file,
                serde_json::to_vec_pretty(&*s).unwrap_or_default(),
            );
        }
        self.changed();
        true
    }
}
