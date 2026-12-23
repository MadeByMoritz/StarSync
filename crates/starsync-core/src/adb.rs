// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The debugging bridge of Android (`adb`), which carries StarSync over
//! USB. It is a program of its own that the system brings; here it is only
//! called. `STARSYNC_ADB` names another one than the `adb` on the path.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// A device as `adb devices -l` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub serial: String,
    /// `device` when it can be used, else `unauthorized`, `offline` …
    pub state: String,
    pub model: String,
}

impl Listed {
    pub fn usable(&self) -> bool {
        self.state == "device"
    }
}

/// Reads the listing of `adb devices -l`.
pub fn parse_devices(text: &str) -> Vec<Listed> {
    text.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let serial = words.next()?.to_owned();
            let state = words.next()?.to_owned();
            if serial.starts_with('*') {
                return None;
            }
            let model = words
                .find_map(|w| w.strip_prefix("model:"))
                .unwrap_or_default()
                .replace('_', " ");
            Some(Listed {
                serial,
                state,
                model,
            })
        })
        .collect()
}

fn program() -> std::ffi::OsString {
    std::env::var_os("STARSYNC_ADB").unwrap_or_else(|| "adb".into())
}

fn run<I, S>(serial: Option<&str>, args: I, input: Option<&[u8]>) -> io::Result<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut c = Command::new(program());
    if let Some(s) = serial {
        c.arg("-s").arg(s);
    }
    c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    c.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = c.spawn()?;
    if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(bytes)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(io::Error::other(format!("adb: {}", why.trim())));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether there is a debugging bridge at all.
pub fn available() -> bool {
    Command::new(program())
        .arg("version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn devices() -> io::Result<Vec<Listed>> {
    run(None, ["devices", "-l"], None).map(|t| parse_devices(&t))
}

/// Runs a command on the device and returns what it printed.
pub fn shell(serial: &str, command: &str) -> io::Result<String> {
    run(Some(serial), ["shell", command], None)
}

/// Opens a port on this computer that leads to a local socket of the
/// device, and returns the port.
pub fn forward(serial: &str, socket: &str) -> io::Result<u16> {
    let out = run(
        Some(serial),
        ["forward", "tcp:0", &format!("localabstract:{socket}")],
        None,
    )?;
    out.trim()
        .parse()
        .map_err(|_| io::Error::other(format!("adb forward said {out:?}")))
}

pub fn unforward(serial: &str, port: u16) {
    let _ = run(
        Some(serial),
        ["forward", "--remove", &format!("tcp:{port}")],
        None,
    );
}

pub fn install(serial: &str, apk: &Path) -> io::Result<()> {
    run(
        Some(serial),
        [OsStr::new("install"), OsStr::new("-r"), apk.as_os_str()],
        None,
    )
    .map(drop)
}

pub fn push(serial: &str, from: &Path, to: &str) -> io::Result<()> {
    run(
        Some(serial),
        [OsStr::new("push"), from.as_os_str(), OsStr::new(to)],
        None,
    )
    .map(drop)
}

/// Starts a command on the device that keeps running; its input and
/// output are pipes.
pub fn spawn(serial: &str, command: &str) -> io::Result<Child> {
    Command::new(program())
        .args(["-s", serial, "shell", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_is_read() {
        let text = "* daemon started successfully\nList of devices attached\n\
            emulator-5554          device product:sdk_x86_64 model:Android_SDK_built_for_x86_64 device:emu64x transport_id:1\n\
            R58N123ABC             unauthorized usb:1-2 transport_id:3\n\
            0a1b2c3d\toffline\n\n";
        let d = parse_devices(text);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].serial, "emulator-5554");
        assert!(d[0].usable());
        assert_eq!(d[0].model, "Android SDK built for x86 64");
        assert_eq!(d[1].state, "unauthorized");
        assert!(!d[1].usable() && d[1].model.is_empty());
        assert_eq!(d[2].state, "offline");
        assert!(parse_devices("").is_empty());
        assert!(parse_devices("List of devices attached\n").is_empty());
    }
}
