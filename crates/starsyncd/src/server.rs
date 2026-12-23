// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The socket the window and the command line talk to.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use starsync_core::adb;
use starsync_core::ipc::{socket_path, Reply, Request, Status};
use starsync_core::proto::{Message, CLIPBOARD_LIMIT};

use crate::hub::{lock, Hub};
use crate::session;

pub fn listen(hub: &Arc<Hub>) -> io::Result<()> {
    let path = socket_path();
    // A socket nobody answers on is a leftover; one that answers means the
    // service runs already.
    if UnixStream::connect(&path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "the service runs already",
        ));
    }
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let hub = hub.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let hub = hub.clone();
            thread::spawn(move || {
                let _ = client(&hub, stream);
            });
        }
    });
    Ok(())
}

fn write(stream: &mut UnixStream, reply: &Reply) -> io::Result<()> {
    let mut line = serde_json::to_string(reply).map_err(io::Error::other)?;
    line.push('\n');
    stream.write_all(line.as_bytes())
}

fn client(hub: &Arc<Hub>, stream: UnixStream) -> io::Result<()> {
    let mut out = stream.try_clone()?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        if line.len() > 1 << 20 {
            return Ok(());
        }
        let request = match serde_json::from_str::<Request>(&line) {
            Ok(r) => r,
            Err(e) => {
                write(
                    &mut out,
                    &Reply {
                        ok: false,
                        error: Some(e.to_string()),
                        state: None,
                    },
                )?;
                continue;
            }
        };
        if request == Request::Watch {
            let (tx, rx) = mpsc::channel();
            hub.watch(tx);
            loop {
                write(
                    &mut out,
                    &Reply {
                        ok: true,
                        error: None,
                        state: Some(hub.state()),
                    },
                )?;
                if rx.recv().is_err() {
                    return Ok(());
                }
                // Several changes in a row are one new state.
                while rx.try_recv().is_ok() {}
            }
        }
        let ok = act(hub, request);
        write(
            &mut out,
            &Reply {
                ok,
                error: None,
                state: Some(hub.state()),
            },
        )?;
    }
    Ok(())
}

fn act(hub: &Arc<Hub>, request: Request) -> bool {
    match request {
        Request::State | Request::Watch => true,
        Request::Pair { serial } => session::pair(hub, &serial),
        Request::Unpair { serial } => session::unpair(hub, &serial),
        Request::Forget { fingerprint } => {
            let connected = lock(&hub.devices)
                .values()
                .find(|d| d.state.fingerprint == fingerprint && d.link.is_some())
                .map(|d| d.state.serial.clone());
            match connected {
                Some(serial) => session::unpair(hub, &serial),
                None => {
                    let done = lock(&hub.trusted).remove(&fingerprint).is_ok();
                    hub.changed();
                    done
                }
            }
        }
        Request::Ring { serial, on } => hub.send(&serial, Message::Ring { on }),
        Request::Send { serial, paths } => {
            !paths.is_empty() && session::send_files(hub, &serial, paths)
        }
        Request::Url { serial, url } => {
            (url.starts_with("https://") || url.starts_with("http://"))
                && hub.send(&serial, Message::Url { url })
        }
        Request::Clipboard { serial, text } => {
            text.len() <= CLIPBOARD_LIMIT && hub.send(&serial, Message::Clipboard { text })
        }
        Request::Dismiss { serial, key } => hub.send(&serial, Message::Dismiss { key }),
        Request::Install { serial } => {
            let missing = lock(&hub.devices)
                .get(&serial)
                .is_some_and(|d| d.state.status == Status::NoApp);
            match (&hub.apk, missing) {
                (Some(apk), true) => {
                    hub.with(&serial, |d| d.state.status = Status::Starting);
                    let done = adb::install(&serial, apk).is_ok();
                    hub.with(&serial, |d| {
                        d.state.status = if done { Status::Offline } else { Status::NoApp }
                    });
                    done
                }
                _ => false,
            }
        }
        Request::Set { name, on } => hub.set(&name, on),
    }
}
