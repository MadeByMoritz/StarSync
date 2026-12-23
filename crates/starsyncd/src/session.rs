// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! One phone, from the moment the debugging bridge lists it: start the
//! app, connect, and then everything it says until the connection ends.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};
use starsync_core::adb;
use starsync_core::files::{checksum, safe_name, Arriving};
use starsync_core::identity::{code, Phone};
use starsync_core::ipc::{Note, Status, Transfer};
use starsync_core::link::{self, Incoming, Link};
use starsync_core::proto::{Frame, Message, CHUNK_DATA, CLIPBOARD_LIMIT, VERSION};

use crate::hub::{lock, Dev, Hub, PACKAGE};
use crate::text::t;

/// Transfers shown per phone; older ones drop off the list.
const TRANSFERS: usize = 20;
/// Notifications remembered per phone.
const NOTES: usize = 200;

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn settle(d: &mut Dev) {
    if d.link.is_some() {
        d.state.status = if d.state.wanted && d.state.offered {
            Status::Paired
        } else {
            Status::Unpaired
        };
    }
}

/// Looks after a phone until its connection ends.
pub fn serve(hub: &Arc<Hub>, serial: &str) -> io::Result<()> {
    if !adb::shell(serial, &format!("pm path {PACKAGE}"))?.contains("package:") {
        hub.with(serial, |d| d.state.status = Status::NoApp);
        return Ok(());
    }
    hub.with(serial, |d| d.state.status = Status::Starting);
    let _ = adb::shell(
        serial,
        &format!("am start-foreground-service -n {PACKAGE}/.SyncService"),
    );
    let port = adb::forward(serial, "starsync")?;
    let result = talk(hub, serial, port);
    adb::unforward(serial, port);
    ended(hub, serial);
    result
}

/// Puts away what was known through a connection that is over.
pub fn ended(hub: &Hub, serial: &str) {
    hub.with(serial, |d| {
        d.link = None;
        d.state.status = Status::Offline;
        d.state.notifications.clear();
        d.state.battery = None;
        d.state.offered = false;
    });
    if let Some(n) = &hub.notes {
        n.close_all(serial);
    }
}

fn dial(hub: &Hub, port: u16) -> io::Result<(Arc<Link>, Incoming)> {
    let mut last = io::Error::from(io::ErrorKind::NotConnected);
    for _ in 0..20 {
        let tried = TcpStream::connect(("127.0.0.1", port)).and_then(|s| {
            s.set_nodelay(true)?;
            link::connect(&hub.identity, s)
        });
        match tried {
            Ok(pair) => return Ok(pair),
            Err(e) => last = e,
        }
        thread::sleep(Duration::from_millis(300));
    }
    Err(last)
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

fn talk(hub: &Arc<Hub>, serial: &str, port: u16) -> io::Result<()> {
    let (link, incoming) = dial(hub, port)?;
    converse(hub, serial, link, incoming)
}

/// Everything after the handshake, whatever carries the connection.
pub fn converse(
    hub: &Arc<Hub>,
    serial: &str,
    link: Arc<Link>,
    mut incoming: Incoming,
) -> io::Result<()> {
    link.send(&Frame::Message(Message::Hello {
        v: VERSION,
        id: hub.identity.id.clone(),
        name: hub.identity.name.clone(),
        kind: "desktop".into(),
    }))?;
    let Frame::Message(Message::Hello { v, id, name, .. }) = incoming.frame()? else {
        return Err(bad("no greeting"));
    };
    if v != VERSION {
        return Err(bad("another version"));
    }
    // One connection per phone, and the cable wins: it can do more.
    let by_cable = !serial.starts_with("bt-");
    let other = lock(&hub.devices)
        .values()
        .find(|d| d.state.serial != serial && d.state.fingerprint == link.peer && d.link.is_some())
        .map(|d| (d.state.serial.clone(), d.link.clone()));
    match other {
        Some((_, Some(theirs))) if by_cable => theirs.close(),
        Some(_) => {
            link.close();
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "connected by cable already",
            ));
        }
        None => {}
    }
    let wanted = lock(&hub.trusted).has(&link.peer);
    hub.with(serial, |d| {
        d.link = Some(link.clone());
        d.state.name = clip(&name, 80);
        d.state.fingerprint = link.peer.clone();
        d.state.code = code(&hub.identity.fingerprint(), &link.peer);
        d.state.wanted = wanted;
        d.state.offered = false;
        settle(d);
    });
    if wanted {
        // Said on every connection; the phone does the same.
        link.send(&Frame::Message(Message::Pair))?;
    }
    let mut arriving: HashMap<u32, Arriving> = HashMap::new();
    let phone = Phone {
        name: clip(&name, 80),
        id,
    };
    loop {
        match incoming.frame()? {
            Frame::Message(m) => hear(hub, serial, &link, &phone, m, &mut arriving)?,
            Frame::Chunk { transfer, data } => {
                let Some(a) = arriving.get_mut(&transfer) else {
                    continue;
                };
                if a.write(&data).is_err() {
                    arriving.remove(&transfer);
                    progress(hub, serial, false, transfer, 0, Some(false));
                    link.send(&Frame::Message(Message::FileErr {
                        id: transfer,
                        why: "write".into(),
                    }))?;
                } else {
                    progress(hub, serial, false, transfer, data.len() as u64, None);
                }
            }
        }
    }
}

/// Notes how far a transfer is; `good` ends it.
fn progress(hub: &Hub, serial: &str, outgoing: bool, id: u32, more: u64, good: Option<bool>) {
    let mut tell = good.is_some();
    if let Some(d) = lock(&hub.devices).get_mut(serial) {
        let at = d.transfer_ids.iter().rposition(|k| *k == (outgoing, id));
        if let Some(tr) = at.and_then(|i| d.state.transfers.get_mut(i)) {
            // Not every piece is worth waking the window for.
            tell |= (tr.done + more) / (1 << 20) != tr.done / (1 << 20);
            tr.done += more;
            if good.is_some() {
                tr.good = good;
            }
        }
    }
    if tell {
        hub.changed();
    }
}

/// Says on the desktop how a file sent to the phone fared: who sends from
/// the file manager or the bar has no window of StarSync open to see it.
fn sent(hub: &Hub, serial: &str, id: u32, phone: &str, arrived: bool) {
    let Some(notes) = &hub.notes else {
        return;
    };
    let name = lock(&hub.devices).get(serial).and_then(|d| {
        let at = d.transfer_ids.iter().rposition(|k| *k == (true, id))?;
        d.state.transfers.get(at).map(|tr| tr.name.clone())
    });
    let Some(name) = name else {
        return;
    };
    let (title, outcome) = if arrived {
        (
            format!("{} {phone}", t("Datei an", "File to")),
            t("ist angekommen", "has arrived"),
        )
    } else {
        (
            format!("{} {phone}", t("Datei an", "File to")),
            t("ist nicht angekommen", "did not arrive"),
        )
    };
    notes.say(&title, &format!("{name}\n{outcome}"));
}

fn begin(hub: &Hub, serial: &str, outgoing: bool, id: u32, name: &str, size: i64) {
    hub.with(serial, |d| {
        d.state.transfers.push(Transfer {
            name: name.to_owned(),
            outgoing,
            size,
            done: 0,
            good: None,
        });
        d.transfer_ids.push((outgoing, id));
        while d.state.transfers.len() > TRANSFERS {
            d.state.transfers.remove(0);
            d.transfer_ids.remove(0);
        }
    });
}

fn hear(
    hub: &Arc<Hub>,
    serial: &str,
    link: &Arc<Link>,
    phone: &Phone,
    message: Message,
    arriving: &mut HashMap<u32, Arriving>,
) -> io::Result<()> {
    match message {
        Message::Pair => {
            let mut both = false;
            let mut code = String::new();
            hub.with(serial, |d| {
                d.state.offered = true;
                settle(d);
                both = d.state.wanted;
                code = d.state.code.clone();
            });
            if both {
                link.send(&Frame::Message(Message::Sync))?;
                let now = lock(&hub.playing).clone();
                if !now.bus.is_empty() {
                    link.send(&Frame::Message(now.message()))?;
                }
            } else if let Some(n) = &hub.notes {
                n.say(
                    &format!("{} {}", phone.name, t("möchte koppeln", "wants to pair")),
                    &format!(
                        "{} {} {}. {}",
                        t("Code", "Code"),
                        &code[..3.min(code.len())],
                        &code[3.min(code.len())..],
                        t(
                            "In StarSync bestätigen, wenn das Telefon denselben zeigt.",
                            "Confirm in StarSync if the phone shows the same."
                        )
                    ),
                );
            }
            return Ok(());
        }
        Message::Unpair => {
            let _ = lock(&hub.trusted).remove(&link.peer);
            hub.with(serial, |d| {
                d.state.wanted = false;
                d.state.offered = false;
                d.state.notifications.clear();
                settle(d);
            });
            if let Some(n) = &hub.notes {
                n.close_all(serial);
            }
            arriving.clear();
            return Ok(());
        }
        Message::Ping => return link.send(&Frame::Message(Message::Pong)),
        _ => {}
    }
    if hub.paired_link(serial).is_none() {
        // Nothing else is heard from a phone that is not trusted.
        return Ok(());
    }
    let settings = *lock(&hub.settings);
    match message {
        Message::Battery { level, charging } => hub.with(serial, |d| {
            d.state.battery = Some(level.min(100));
            d.state.charging = charging;
        }),
        Message::Notification {
            key,
            package,
            app,
            title,
            text,
            icon,
            ..
        } if settings.notifications => {
            let (key, app, title, text) = (
                clip(&key, 300),
                clip(&app, 100),
                clip(&title, 300),
                clip(&text, 4000),
            );
            let icon = icon.and_then(|b| save_icon(&hub.cache, &package, &b));
            if let Some(n) = &hub.notes {
                let head = if title.is_empty() {
                    app.clone()
                } else {
                    title.clone()
                };
                n.show(serial, &key, &app, &head, &text, icon.as_deref());
            }
            hub.with(serial, |d| {
                d.state.notifications.retain(|n| n.key != key);
                d.state.notifications.push(Note {
                    key,
                    app,
                    title,
                    text,
                });
                if d.state.notifications.len() > NOTES {
                    d.state.notifications.remove(0);
                }
            });
        }
        Message::NotificationGone { key } => {
            if let Some(n) = &hub.notes {
                n.close(serial, &key);
            }
            hub.with(serial, |d| d.state.notifications.retain(|n| n.key != key));
        }
        Message::Clipboard { text } if settings.clipboard && text.len() <= CLIPBOARD_LIMIT => {
            *lock(&hub.echo) = text.clone();
            crate::clipboard::set(&text);
        }
        Message::Url { url } if url.starts_with("https://") || url.starts_with("http://") => {
            let url = clip(&url, 4096);
            if !url.chars().any(char::is_control) {
                let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
            }
        }
        Message::File { id, name, size } => {
            let name = safe_name(&name);
            match Arriving::start(&hub.downloads, &name, size) {
                Ok(a) if settings.files => {
                    arriving.insert(id, a);
                    begin(hub, serial, false, id, &name, size);
                }
                _ => link.send(&Frame::Message(Message::FileErr {
                    id,
                    why: "refused".into(),
                }))?,
            }
        }
        Message::FileEnd { id, sha256 } => {
            if let Some(a) = arriving.remove(&id) {
                match a.finish(&sha256) {
                    Ok(path) => {
                        progress(hub, serial, false, id, 0, Some(true));
                        link.send(&Frame::Message(Message::FileOk { id }))?;
                        if let Some(n) = &hub.notes {
                            let name = path
                                .file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            n.say(
                                &format!("{} {}", t("Datei von", "File from"), phone.name),
                                &format!(
                                    "{name}\n{}",
                                    path.parent().unwrap_or(Path::new("/")).display()
                                ),
                            );
                        }
                    }
                    Err(_) => {
                        progress(hub, serial, false, id, 0, Some(false));
                        link.send(&Frame::Message(Message::FileErr {
                            id,
                            why: "checksum".into(),
                        }))?;
                    }
                }
            }
        }
        Message::FileCancel { id } => {
            if arriving.remove(&id).is_some() {
                progress(hub, serial, false, id, 0, Some(false));
            }
        }
        Message::MediaDo { action } => crate::media::act(hub, &action),
        Message::FileOk { id } => {
            progress(hub, serial, true, id, 0, Some(true));
            sent(hub, serial, id, &phone.name, true);
        }
        Message::FileErr { id, .. } => {
            progress(hub, serial, true, id, 0, Some(false));
            sent(hub, serial, id, &phone.name, false);
        }
        _ => {}
    }
    Ok(())
}

/// Decodes Base64 as Android writes it without line breaks.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Keeps the icon of an app of the phone; the name of the file comes from
/// its checksum, never from what the phone says.
fn save_icon(cache: &Path, package: &str, icon: &str) -> Option<PathBuf> {
    if icon.len() > 48 * 1024 {
        return None;
    }
    let bytes = base64(icon)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let dir = cache.join("icons");
    fs::create_dir_all(&dir).ok()?;
    let mut h = Sha256::new();
    h.update(package.as_bytes());
    h.update(&bytes);
    let path = dir.join(format!("{}.png", &checksum(h)[..24]));
    if !path.exists() {
        fs::write(&path, bytes).ok()?;
    }
    Some(path)
}

/// Sends files to a phone, one after the other, on a thread of its own.
pub fn send_files(hub: &Arc<Hub>, serial: &str, paths: Vec<PathBuf>) -> bool {
    let Some(link) = hub.paired_link(serial) else {
        return false;
    };
    let (hub, serial) = (hub.clone(), serial.to_owned());
    thread::spawn(move || {
        for path in paths {
            let id = {
                let mut devices = lock(&hub.devices);
                let Some(d) = devices.get_mut(&serial) else {
                    return;
                };
                d.next_transfer += 1;
                d.next_transfer
            };
            let name = path
                .file_name()
                .map(|f| safe_name(&f.to_string_lossy()))
                .unwrap_or_default();
            if send_one(&hub, &serial, &link, id, &path, &name).is_err() {
                progress(&hub, &serial, true, id, 0, Some(false));
                let _ = link.send(&Frame::Message(Message::FileCancel { id }));
            }
        }
    });
    true
}

fn send_one(
    hub: &Hub,
    serial: &str,
    link: &Link,
    id: u32,
    path: &Path,
    name: &str,
) -> io::Result<()> {
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        begin(hub, serial, true, id, name, 0);
        return Err(bad("not a file"));
    }
    let size = i64::try_from(meta.len()).map_err(|_| bad("size"))?;
    begin(hub, serial, true, id, name, size);
    link.send(&Frame::Message(Message::File {
        id,
        name: name.to_owned(),
        size,
    }))?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_DATA];
    let mut left = meta.len();
    while left > 0 {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Err(bad("the file became shorter"));
        }
        let n = n.min(left as usize);
        digest.update(&buffer[..n]);
        link.send(&Frame::Chunk {
            transfer: id,
            data: buffer[..n].to_vec(),
        })?;
        left -= n as u64;
        progress(hub, serial, true, id, n as u64, None);
    }
    link.send(&Frame::Message(Message::FileEnd {
        id,
        sha256: checksum(digest),
    }))
}

/// What the user asked for about pairing.
pub fn pair(hub: &Hub, serial: &str) -> bool {
    let Some(link) = hub.link(serial) else {
        return false;
    };
    let mut both = false;
    let mut name = String::new();
    hub.with(serial, |d| {
        d.state.wanted = true;
        settle(d);
        both = d.state.offered;
        name = d.state.name.clone();
    });
    let _ = lock(&hub.trusted).add(
        &link.peer,
        Phone {
            name,
            id: String::new(),
        },
    );
    let mut sent = link.send(&Frame::Message(Message::Pair)).is_ok();
    if both {
        sent &= link.send(&Frame::Message(Message::Sync)).is_ok();
        let now = lock(&hub.playing).clone();
        if !now.bus.is_empty() {
            sent &= link.send(&Frame::Message(now.message())).is_ok();
        }
    }
    hub.changed();
    sent
}

pub fn unpair(hub: &Hub, serial: &str) -> bool {
    let Some(link) = hub.link(serial) else {
        return false;
    };
    let _ = lock(&hub.trusted).remove(&link.peer);
    let _ = link.send(&Frame::Message(Message::Unpair));
    hub.with(serial, |d| {
        d.state.wanted = false;
        d.state.offered = false;
        d.state.notifications.clear();
        settle(d);
    });
    if let Some(n) = &hub.notes {
        n.close_all(serial);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_decoded() {
        assert_eq!(base64("aGFsbG8=").unwrap(), b"hallo");
        assert_eq!(base64("aGFsbG8h").unwrap(), b"hallo!");
        assert_eq!(base64("").unwrap(), b"");
        assert!(base64("a b").is_none());
    }

    #[test]
    fn only_small_pngs_become_icons() {
        let dir = std::env::temp_dir().join(format!("starsync-icons-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // "\x89PNG\r\n\x1a\n" and one more byte.
        let png = "iVBORw0KGgoA";
        let a = save_icon(&dir, "../../evil", png).unwrap();
        assert_eq!(a.parent().unwrap(), dir.join("icons"));
        assert_eq!(save_icon(&dir, "../../evil", png).unwrap(), a);
        assert!(save_icon(&dir, "p", "aGFsbG8=").is_none(), "not a PNG");
        assert!(
            save_icon(&dir, "p", &"A".repeat(60_000)).is_none(),
            "too large"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
