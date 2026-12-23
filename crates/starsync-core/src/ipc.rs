// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! How the window and the command line talk to the service: lines of JSON
//! over a socket in the runtime directory of the user.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    /// What the service knows right now.
    State,
    /// The state now and again after every change, until the line closes.
    Watch,
    /// The user wants this phone, or agrees to its request.
    Pair {
        serial: String,
    },
    /// Ends the trust with a connected phone.
    Unpair {
        serial: String,
    },
    /// Ends the trust with a phone that is not connected.
    Forget {
        fingerprint: String,
    },
    Ring {
        serial: String,
        on: bool,
    },
    /// Sends files to the phone.
    Send {
        serial: String,
        paths: Vec<PathBuf>,
    },
    Url {
        serial: String,
        url: String,
    },
    /// Sends text to the clipboard of the phone.
    Clipboard {
        serial: String,
        text: String,
    },
    /// Puts the app on a phone that does not have it.
    Install {
        serial: String,
    },
    /// Removes a notification on the phone.
    Dismiss {
        serial: String,
        key: String,
    },
    /// Switches a part of StarSync on or off.
    Set {
        name: String,
        on: bool,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The phone asks its user whether this computer may debug it.
    Unauthorized,
    #[default]
    Offline,
    /// The app is not on the phone.
    NoApp,
    /// The app is being started and connected to.
    Starting,
    /// Connected; one side or both have not agreed to pair yet.
    Unpaired,
    Paired,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub key: String,
    pub app: String,
    pub title: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub name: String,
    /// Towards the phone.
    pub outgoing: bool,
    pub size: i64,
    pub done: u64,
    /// `None` while it runs, then whether it arrived whole.
    pub good: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Device {
    /// What names the phone here: the serial number of the debugging
    /// bridge, or `bt-` and its Bluetooth address.
    pub serial: String,
    /// `usb` or `bluetooth`.
    #[serde(default)]
    pub transport: String,
    pub model: String,
    /// The name the phone gives itself.
    pub name: String,
    pub status: Status,
    pub fingerprint: String,
    /// The six digits to compare while pairing.
    pub code: String,
    /// The user here agreed to pair.
    pub wanted: bool,
    /// The phone agreed to pair.
    pub offered: bool,
    pub battery: Option<u8>,
    pub charging: bool,
    pub notifications: Vec<Note>,
    pub transfers: Vec<Transfer>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub fingerprint: String,
    pub name: String,
}

/// Which parts of StarSync are on.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub notifications: bool,
    pub clipboard: bool,
    pub files: bool,
    /// The phone sees and steers what plays on the computer.
    pub media: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notifications: true,
            clipboard: true,
            files: true,
            media: true,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    /// Whether the debugging bridge is installed.
    pub adb: bool,
    pub devices: Vec<Device>,
    pub known: Vec<Known>,
    pub settings: Settings,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
}

/// Where the service listens.
pub fn socket_path() -> PathBuf {
    std::env::var_os("STARSYNC_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let run = std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(std::env::temp_dir);
            run.join("starsync.sock")
        })
}

/// Asks the service once.
pub fn ask(request: &Request) -> io::Result<Reply> {
    let mut stream = UnixStream::connect(socket_path())?;
    let mut line = serde_json::to_string(request).map_err(io::Error::other)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    serde_json::from_str(&answer).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Follows the state of the service; `each` returns false to stop.
pub fn watch(mut each: impl FnMut(State) -> bool) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket_path())?;
    stream.write_all(b"{\"cmd\":\"watch\"}\n")?;
    for line in BufReader::new(stream).lines() {
        let reply: Reply = serde_json::from_str(&line?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if let Some(state) = reply.state {
            if !each(state) {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_plain_lines() {
        let r = Request::Ring {
            serial: "abc".into(),
            on: true,
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"cmd":"ring","serial":"abc","on":true}"#
        );
        let back: Request = serde_json::from_str(r#"{"cmd":"state"}"#).unwrap();
        assert_eq!(back, Request::State);
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"format_disk"}"#).is_err());
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.notifications && s.clipboard && s.files && s.media);
    }
}
