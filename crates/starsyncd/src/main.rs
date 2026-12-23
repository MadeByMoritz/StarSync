// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The service of StarSync. It runs in the session of the user, finds the
//! phones the debugging bridge lists and keeps the connection to each.

mod bluetooth;
mod clipboard;
mod hub;
mod media;
mod notes;
mod renew;
mod server;
mod session;
mod text;
mod tray;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use starsync_core::adb;
use starsync_core::ipc::{Device, Status};

use hub::{lock, Dev, Hub};

/// How often the list of the debugging bridge is read.
const LOOK: Duration = Duration::from_secs(2);

fn main() {
    let own = renew::Own::at_start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {}
        Some("--version" | "-V") => {
            println!("starsyncd {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(_) => {
            println!("{}", text::t(
                "Aufruf: starsyncd\n\nDer Dienst von StarSync. Er läuft in der Sitzung und wird über starsyncctl oder das Fenster von StarSync bedient.",
                "Usage: starsyncd\n\nThe service of StarSync. It runs in the session and is used through starsyncctl or the window of StarSync.",
            ));
            return;
        }
    }
    let hub = match Hub::new() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("starsyncd: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = server::listen(&hub) {
        eprintln!("starsyncd: {e}");
        std::process::exit(1);
    }
    if let Some(notes) = hub.notes.clone() {
        let hub = hub.clone();
        thread::spawn(move || {
            notes.follow(|serial, key| {
                hub.send(
                    serial,
                    starsync_core::proto::Message::Dismiss {
                        key: key.to_owned(),
                    },
                );
                hub.with(serial, |d| d.state.notifications.retain(|n| n.key != key));
            });
        });
    }
    // What is copied on the desktop goes to every phone that is trusted.
    let (copied, texts) = std::sync::mpsc::channel::<String>();
    if clipboard::start(copied) {
        let hub = hub.clone();
        thread::spawn(move || {
            for text in texts {
                if !lock(&hub.settings).clipboard || *lock(&hub.echo) == text {
                    continue;
                }
                let serials: Vec<String> = lock(&hub.devices).keys().cloned().collect();
                for serial in serials {
                    hub.send(
                        &serial,
                        starsync_core::proto::Message::Clipboard { text: text.clone() },
                    );
                }
            }
        });
    }
    {
        let hub = hub.clone();
        thread::spawn(move || bluetooth::run(&hub));
    }
    {
        let hub = hub.clone();
        thread::spawn(move || media::run(&hub));
    }
    {
        let hub = hub.clone();
        thread::spawn(move || tray::run(&hub));
    }
    let mut pass = 0u32;
    let mut other = 0u32;
    loop {
        if hub.adb {
            look(&hub, pass);
        }
        pass = pass.wrapping_add(1);
        // An update put a newer service on the disk: it takes over, but not
        // in the middle of a file. The phones find the new one by
        // themselves, as after any other start.
        other = match &own {
            Some(own) if own.replaced() => other + 1,
            _ => 0,
        };
        if other >= renew::SETTLED && !transferring(&hub) {
            if let Some(own) = &own {
                eprintln!("starsyncd: a newer service was installed, it takes over");
                let failed = own.start_again();
                eprintln!("starsyncd: the newer service did not start: {failed}");
                other = 0;
            }
        }
        thread::sleep(LOOK);
    }
}

/// Whether a file is on its way to or from a phone.
fn transferring(hub: &Arc<Hub>) -> bool {
    lock(&hub.devices)
        .values()
        .any(|d| d.state.transfers.iter().any(|t| t.good.is_none()))
}

/// Compares the phones that are known with what the bridge lists now.
fn look(hub: &Arc<Hub>, pass: u32) {
    let Ok(listed) = adb::devices() else {
        return;
    };
    let mut start = Vec::new();
    let mut changed = false;
    {
        let mut devices = lock(&hub.devices);
        let before = devices.len();
        // Phones on Bluetooth are looked after elsewhere.
        devices.retain(|serial, d| {
            d.served || serial.starts_with("bt-") || listed.iter().any(|l| &l.serial == serial)
        });
        changed |= devices.len() != before;
        for l in &listed {
            let d = devices.entry(l.serial.clone()).or_insert_with(|| {
                changed = true;
                Dev {
                    state: Device {
                        serial: l.serial.clone(),
                        transport: "usb".into(),
                        ..Device::default()
                    },
                    link: None,
                    next_transfer: 0,
                    served: false,
                    transfer_ids: Vec::new(),
                }
            });
            if d.state.model != l.model {
                d.state.model = l.model.clone();
                changed = true;
            }
            if d.served {
                continue;
            }
            let status = match (l.usable(), l.state.as_str()) {
                (true, _) => d.state.status,
                (false, "unauthorized") => Status::Unauthorized,
                _ => Status::Offline,
            };
            changed |= status != d.state.status;
            d.state.status = status;
            // A phone without the app is asked again only now and then.
            if l.usable() && (d.state.status != Status::NoApp || pass.is_multiple_of(5)) {
                d.served = true;
                start.push(l.serial.clone());
            }
        }
    }
    if changed {
        hub.changed();
    }
    for serial in start {
        let hub = hub.clone();
        thread::spawn(move || {
            if let Err(e) = session::serve(&hub, &serial) {
                eprintln!("starsyncd: {serial}: {e}");
            }
            hub.with(&serial, |d| d.served = false);
        });
    }
}
