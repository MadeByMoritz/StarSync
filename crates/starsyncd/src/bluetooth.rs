// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Phones over Bluetooth. The app offers a serial service (RFCOMM) with
//! the number of StarSync; here BlueZ is asked to connect to it on every
//! paired phone that has it, and hands over the socket. What is spoken on
//! it is the same as over the cable.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use starsync_core::ipc::{Device, Status};
use starsync_core::link;
use starsync_core::proto::BLUETOOTH_UUID;
use zbus::fdo::ManagedObjects;
use zbus::{Connection, ObjectPath, OwnedVariant, Variant};

use crate::hub::{lock, Dev, Hub};
use crate::session;

const BLUEZ: &str = "org.bluez";
/// Where BlueZ finds the profile of StarSync on the bus.
const PROFILE: &str = "/de/madebymoritz/starsync";
/// How often the paired phones are looked through.
const LOOK: Duration = Duration::from_secs(6);

type Props = HashMap<String, OwnedVariant>;

/// What BlueZ calls when a connection stands.
struct Profile(Mutex<Sender<(String, OwnedFd)>>);

#[zbus::interface(name = "org.bluez.Profile1")]
impl Profile {
    async fn new_connection(&self, device: ObjectPath<'_>, fd: zbus::OwnedFd, _properties: Props) {
        let tx = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = tx.send((device.as_str().to_owned(), fd.into()));
    }

    async fn request_disconnection(&self, _device: ObjectPath<'_>) {}

    async fn release(&self) {}
}

fn text(props: &Props, key: &str) -> Option<String> {
    match props.get(key).map(|v| &**v) {
        Some(Variant::Str(s)) => Some(s.as_str().to_owned()),
        _ => None,
    }
}

/// Path, address and name of every paired phone that offers StarSync.
pub fn candidates(objects: &ManagedObjects) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (path, ifaces) in objects {
        let Some(props) = ifaces
            .iter()
            .find(|(name, _)| name.as_str() == "org.bluez.Device1")
            .map(|(_, p)| p)
        else {
            continue;
        };
        let paired = matches!(props.get("Paired").map(|v| &**v), Some(Variant::Bool(true)));
        let services = props
            .get("UUIDs")
            .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
            .unwrap_or_default();
        if !paired
            || !services
                .iter()
                .any(|u| u.eq_ignore_ascii_case(BLUETOOTH_UUID))
        {
            continue;
        }
        if let Some(address) = text(props, "Address") {
            let name = text(props, "Alias").unwrap_or_else(|| address.clone());
            out.push((path.as_str().to_owned(), address, name));
        }
    }
    out.sort();
    out
}

fn address() -> Option<String> {
    std::env::var("STARSYNC_BLUEZ_BUS").ok()
}

async fn connect(profile: Profile) -> zbus::Result<Connection> {
    // Another bus than the system's is for tests with a stand-in BlueZ.
    let builder = match address() {
        Some(a) => zbus::connection::Builder::address(a.as_str()),
        None => zbus::connection::Builder::system(),
    };
    builder.serve_at(PROFILE, profile).build().await
}

async fn register(conn: &Connection) -> zbus::Result<()> {
    let manager = zbus::Proxy::new(conn, BLUEZ, "/org/bluez", "org.bluez.ProfileManager1").await?;
    let options: HashMap<&str, Variant<'_>> = HashMap::from([
        ("Name", Variant::from("StarSync")),
        ("Role", Variant::from("client")),
        ("RequireAuthentication", Variant::from(true)),
        ("AutoConnect", Variant::from(false)),
    ]);
    let path = ObjectPath::try_from(PROFILE)?;
    // Somebody who switched Bluetooth off does not want it started.
    let flags = zbus::proxy::MethodFlags::NO_AUTO_START;
    manager
        .call_with_flags::<_, _, ()>("RegisterProfile", flags, &(path, BLUETOOTH_UUID, options))
        .await?;
    Ok(())
}

async fn objects(conn: &Connection) -> zbus::Result<ManagedObjects> {
    let bluez = zbus::Proxy::new(conn, BLUEZ, "/", "org.freedesktop.DBus.ObjectManager").await?;
    let flags = zbus::proxy::MethodFlags::NO_AUTO_START;
    bluez
        .call_with_flags("GetManagedObjects", flags, &())
        .await?
        .ok_or(zbus::Error::InvalidReply)
}

async fn dial(conn: &Connection, path: &str) -> zbus::Result<()> {
    let device = zbus::Proxy::new(conn, BLUEZ, path, "org.bluez.Device1").await?;
    device
        .call::<_, _, ()>("ConnectProfile", &BLUETOOTH_UUID)
        .await
}

fn key(address: &str) -> String {
    format!("bt-{address}")
}

/// Runs for as long as the service does. Without BlueZ it tries again
/// from time to time: Bluetooth may be switched on later.
pub fn run(hub: &Arc<Hub>) {
    loop {
        let (tx, rx) = mpsc::channel::<(String, OwnedFd)>();
        let conn = zbus::block_on(async {
            let conn = connect(Profile(Mutex::new(tx))).await?;
            register(&conn).await?;
            Ok::<_, zbus::Error>(conn)
        });
        if let Ok(conn) = conn {
            serve(hub, &conn, &rx);
        }
        thread::sleep(LOOK * 5);
    }
}

/// Until BlueZ is gone: connects to phones and starts a conversation on
/// every socket that is handed over.
fn serve(hub: &Arc<Hub>, conn: &Connection, sockets: &mpsc::Receiver<(String, OwnedFd)>) {
    // Which phone a path of BlueZ is.
    let mut known: HashMap<String, (String, String)> = HashMap::new();
    loop {
        let Ok(objects) = zbus::block_on(objects(conn)) else {
            return;
        };
        for (path, address, name) in candidates(&objects) {
            known.insert(path.clone(), (address.clone(), name.clone()));
            let serial = key(&address);
            {
                let mut devices = lock(&hub.devices);
                let d = devices.entry(serial.clone()).or_insert_with(|| Dev {
                    state: Device {
                        serial: serial.clone(),
                        transport: "bluetooth".into(),
                        model: name.clone(),
                        ..Device::default()
                    },
                    link: None,
                    next_transfer: 0,
                    served: false,
                    transfer_ids: Vec::new(),
                });
                if d.served {
                    continue;
                }
                d.served = true;
                d.state.status = Status::Starting;
            }
            hub.changed();
            // BlueZ answers when the connection stands or failed; the
            // socket itself arrives through the profile.
            if zbus::block_on(dial(conn, &path)).is_err() {
                hub.with(&serial, |d| {
                    d.served = false;
                    d.state.status = Status::Offline;
                });
            }
        }
        // Phones that are no longer paired drop off the list.
        let kept: Vec<String> = known.values().map(|(a, _)| key(a)).collect();
        let before = lock(&hub.devices).len();
        lock(&hub.devices).retain(|s, d| !s.starts_with("bt-") || d.served || kept.contains(s));
        if lock(&hub.devices).len() != before {
            hub.changed();
        }
        let wait_until = std::time::Instant::now() + LOOK;
        while let Ok((path, fd)) =
            sockets.recv_timeout(wait_until.saturating_duration_since(std::time::Instant::now()))
        {
            let Some((address, _)) = known.get(&path).cloned() else {
                continue;
            };
            let (hub, serial) = (hub.clone(), key(&address));
            thread::spawn(move || {
                let result = link::connect(&hub.identity, fd)
                    .and_then(|(link, incoming)| session::converse(&hub, &serial, link, incoming));
                if let Err(e) = result {
                    eprintln!("starsyncd: {serial}: {e}");
                }
                session::ended(&hub, &serial);
                hub.with(&serial, |d| d.served = false);
            });
        }
    }
}
