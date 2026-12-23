// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The service against a stand-in for BlueZ on a bus of its own and a
//! stand-in for the phone: from the paired device with the service of
//! StarSync to a paired phone, its battery level, what plays on the
//! computer and files in both directions, without any radio.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::Digest;
use starsync_core::identity::{code, Identity};
use starsync_core::ipc::{Reply, State, Status};
use starsync_core::link;
use starsync_core::proto::{Frame, Message, BLUETOOTH_UUID, VERSION};
use zbus::message::Header;
use zbus::{interface, Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

const DEVICE: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";
const OTHER: &str = "/org/bluez/hci0/dev_11_22_33_44_55_66";
const SERIAL: &str = "bt-AA:BB:CC:DD:EE:FF";

/// Who registered a profile: its name on the bus and the path.
type Registered = Arc<Mutex<Option<(String, String)>>>;

struct Manager(Registered);

#[interface(name = "org.bluez.ProfileManager1")]
impl Manager {
    fn register_profile(
        &self,
        #[zbus(header)] header: Header<'_>,
        path: OwnedObjectPath,
        uuid: String,
        options: HashMap<String, OwnedVariant>,
    ) {
        assert_eq!(uuid, BLUETOOTH_UUID);
        assert!(
            matches!(options.get("Role").map(|v| &**v), Some(Variant::Str(s)) if s.as_str() == "client")
        );
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        *self.0.lock().unwrap() = Some((sender, path.as_str().to_owned()));
    }
}

struct Objects;

type Props = HashMap<String, OwnedVariant>;

fn phone_props(address: &str, name: &str, paired: bool, uuid: &str) -> Props {
    let v = |v: Variant<'static>| OwnedVariant::try_from(v).unwrap();
    HashMap::from([
        ("Address".to_owned(), v(Variant::from(address.to_owned()))),
        ("Alias".to_owned(), v(Variant::from(name.to_owned()))),
        ("Paired".to_owned(), v(Variant::from(paired))),
        ("UUIDs".to_owned(), v(Variant::from(vec![uuid.to_owned()]))),
    ])
}

#[interface(name = "org.freedesktop.DBus.ObjectManager")]
impl Objects {
    fn get_managed_objects(&self) -> HashMap<OwnedObjectPath, HashMap<String, Props>> {
        let device = |props| HashMap::from([("org.bluez.Device1".to_owned(), props)]);
        HashMap::from([
            (
                OwnedObjectPath::try_from(DEVICE).unwrap(),
                device(phone_props(
                    "AA:BB:CC:DD:EE:FF",
                    "Telefon",
                    true,
                    BLUETOOTH_UUID,
                )),
            ),
            // A headset: paired, but without the service of StarSync.
            (
                OwnedObjectPath::try_from(OTHER).unwrap(),
                device(phone_props(
                    "11:22:33:44:55:66",
                    "Kopfhörer",
                    true,
                    "0000110b-0000-1000-8000-00805f9b34fb",
                )),
            ),
        ])
    }
}

/// The phone as BlueZ shows it; connecting hands the service one end of a
/// socket pair and the test the other.
struct Phone {
    registered: Registered,
    other_end: Mutex<Sender<UnixStream>>,
}

#[interface(name = "org.bluez.Device1")]
impl Phone {
    async fn connect_profile(
        &self,
        uuid: String,
        #[zbus(connection)] conn: &Connection,
    ) -> zbus::fdo::Result<()> {
        assert_eq!(uuid, BLUETOOTH_UUID);
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (sender, path) = self
            .registered
            .lock()
            .unwrap()
            .clone()
            .expect("no profile registered");
        let properties: HashMap<&str, Variant<'_>> = HashMap::new();
        let device = ObjectPath::try_from(DEVICE).unwrap();
        conn.call_method(
            Some(sender.as_str()),
            path.as_str(),
            Some("org.bluez.Profile1"),
            "NewConnection",
            &(
                device,
                zbus::OwnedFd::from(OwnedFd::from(theirs)),
                properties,
            ),
        )
        .await
        .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.other_end.lock().unwrap().send(ours).unwrap();
        Ok(())
    }
}

/// A media player on the same bus, which also stands in for the session.
struct Player {
    playing: Arc<Mutex<bool>>,
    asked: Arc<Mutex<Vec<&'static str>>>,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    #[zbus(property)]
    fn playback_status(&self) -> String {
        if *self.playing.lock().unwrap() {
            "Playing"
        } else {
            "Paused"
        }
        .to_owned()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        let v = |v: Variant<'static>| OwnedVariant::try_from(v).unwrap();
        HashMap::from([
            (
                "xesam:title".to_owned(),
                v(Variant::from("Sternenstaub".to_owned())),
            ),
            (
                "xesam:artist".to_owned(),
                v(Variant::from(vec!["Die Probe".to_owned()])),
            ),
        ])
    }

    fn play_pause(&self) {
        let mut p = self.playing.lock().unwrap();
        *p = !*p;
        self.asked.lock().unwrap().push("PlayPause");
    }

    fn next(&self) {
        self.asked.lock().unwrap().push("Next");
    }
}

struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("starsync-bt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ask(socket: &Path, line: &str) -> Option<Reply> {
    let mut s = UnixStream::connect(socket).ok()?;
    s.write_all(format!("{line}\n").as_bytes()).ok()?;
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer).ok()?;
    serde_json::from_str(&answer).ok()
}

/// Asks until the state fits or five seconds are over.
fn wait_for(socket: &Path, what: &str, fits: impl Fn(&State) -> bool) -> State {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let state = ask(socket, r#"{"cmd":"state"}"#)
            .and_then(|r| r.state)
            .unwrap_or_default();
        if fits(&state) {
            return state;
        }
        assert!(
            Instant::now() < end,
            "never came: {what}; last state: {state:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_phone_on_bluetooth_is_found_connected_and_paired() {
    let mut bus = match Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(b) => b,
        Err(_) => {
            eprintln!("dbus-daemon is not installed, this test is skipped");
            return;
        }
    };
    let mut address = String::new();
    BufReader::new(bus.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let address = address.trim().to_owned();
    let _bus = Ended(bus);

    let registered: Registered = Arc::default();
    let (other_end, sockets) = mpsc::channel();
    let asked: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let bluez = zbus::block_on(async {
        let conn = zbus::connection::Builder::address(address.as_str())
            .build()
            .await
            .unwrap();
        let s = conn.object_server();
        s.at("/", Objects).await.unwrap();
        s.at("/org/bluez", Manager(registered.clone()))
            .await
            .unwrap();
        s.at(
            DEVICE,
            Phone {
                registered: registered.clone(),
                other_end: Mutex::new(other_end),
            },
        )
        .await
        .unwrap();
        s.at(
            "/org/mpris/MediaPlayer2",
            Player {
                playing: Arc::new(Mutex::new(true)),
                asked: asked.clone(),
            },
        )
        .await
        .unwrap();
        conn.request_name("org.bluez").await.unwrap();
        conn.request_name("org.mpris.MediaPlayer2.test")
            .await
            .unwrap();
        conn
    });

    let dir = scratch();
    let socket = dir.join("starsync.sock");
    let service = Command::new(env!("CARGO_BIN_EXE_starsyncd"))
        .env_clear()
        .env("HOME", &dir)
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("STARSYNC_SOCKET", &socket)
        .env("STARSYNC_ADB", "/nonexistent/adb")
        .env("STARSYNC_BLUEZ_BUS", &address)
        // The same bus stands in for the one of the session.
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .spawn()
        .unwrap();
    let _service = Ended(service);

    // BlueZ was asked to connect, and the socket reached the service.
    let sock = sockets
        .recv_timeout(Duration::from_secs(10))
        .expect("the service did not ask BlueZ to connect");
    let me = Identity::load_or_create(&dir.join("phone")).unwrap();
    let (link, mut incoming) = link::accept(&me, OwnedFd::from(sock)).unwrap();
    let Frame::Message(Message::Hello { v, kind, .. }) = incoming.frame().unwrap() else {
        panic!("no greeting");
    };
    assert_eq!((v, kind.as_str()), (VERSION, "desktop"));
    link.send(&Frame::Message(Message::Hello {
        v: VERSION,
        id: "p".into(),
        name: "Testtelefon".into(),
        kind: "phone".into(),
    }))
    .unwrap();

    let state = wait_for(&socket, "the phone, not paired", |s| {
        s.devices
            .iter()
            .any(|d| d.serial == SERIAL && d.status == Status::Unpaired)
    });
    assert_eq!(
        state.devices.len(),
        1,
        "the headset is no phone of StarSync"
    );
    let d = &state.devices[0];
    assert_eq!(
        (d.transport.as_str(), d.name.as_str()),
        ("bluetooth", "Testtelefon")
    );
    assert_eq!(
        d.code,
        code(&me.fingerprint(), &link.peer),
        "both sides show the same six digits"
    );
    assert_eq!(d.fingerprint, me.fingerprint());

    // Nothing is taken from a phone that is not trusted.
    link.send(&Frame::Message(Message::Battery {
        level: 5,
        charging: false,
    }))
    .unwrap();
    // The user here agrees, then the phone.
    assert!(
        ask(&socket, &format!(r#"{{"cmd":"pair","serial":"{SERIAL}"}}"#))
            .unwrap()
            .ok
    );
    assert_eq!(incoming.frame().unwrap(), Frame::Message(Message::Pair));
    let waiting = wait_for(&socket, "waiting for the phone", |s| {
        s.devices.first().is_some_and(|d| d.wanted)
    });
    assert_eq!(
        (waiting.devices[0].status, waiting.devices[0].battery),
        (Status::Unpaired, None)
    );
    link.send(&Frame::Message(Message::Pair)).unwrap();
    assert_eq!(incoming.frame().unwrap(), Frame::Message(Message::Sync));
    // Once both trust each other the phone learns what plays on the
    // computer, may pause it, and hears that it is paused.
    let media = |playing| {
        Frame::Message(Message::Media {
            player: "test".into(),
            title: "Sternenstaub".into(),
            artist: "Die Probe".into(),
            playing,
        })
    };
    assert_eq!(incoming.frame().unwrap(), media(true));
    for action in ["format_disk", "play_pause"] {
        link.send(&Frame::Message(Message::MediaDo {
            action: action.into(),
        }))
        .unwrap();
    }
    assert_eq!(incoming.frame().unwrap(), media(false));
    assert_eq!(
        *asked.lock().unwrap(),
        ["PlayPause"],
        "only what is known is passed on"
    );
    link.send(&Frame::Message(Message::Battery {
        level: 77,
        charging: true,
    }))
    .unwrap();
    let paired = wait_for(&socket, "paired, with battery", |s| {
        s.devices.first().is_some_and(|d| d.battery == Some(77))
    });
    assert_eq!(
        (paired.devices[0].status, paired.devices[0].charging),
        (Status::Paired, true)
    );
    assert_eq!(paired.known.len(), 1);

    // What the computer sends arrives on the phone.
    assert!(
        ask(
            &socket,
            &format!(r#"{{"cmd":"ring","serial":"{SERIAL}","on":true}}"#)
        )
        .unwrap()
        .ok
    );
    assert_eq!(
        incoming.frame().unwrap(),
        Frame::Message(Message::Ring { on: true })
    );

    // A file from the phone: announced, sent in pieces, checked, and never
    // written anywhere but the download folder, whatever its name says.
    let content: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    let sum = starsync_core::identity::hex(&sha2::Sha256::digest(&content));
    link.send(&Frame::Message(Message::File {
        id: 4,
        name: "../../etc/Urlaub.jpg".into(),
        size: content.len() as i64,
    }))
    .unwrap();
    for piece in content.chunks(60_000) {
        link.send(&Frame::Chunk {
            transfer: 4,
            data: piece.to_vec(),
        })
        .unwrap();
    }
    link.send(&Frame::Message(Message::FileEnd { id: 4, sha256: sum }))
        .unwrap();
    assert_eq!(
        incoming.frame().unwrap(),
        Frame::Message(Message::FileOk { id: 4 })
    );
    let arrived = dir.join("Downloads/StarSync/Urlaub.jpg");
    assert_eq!(std::fs::read(&arrived).unwrap(), content);
    assert!(!dir.join("etc").exists());
    // One with a wrong checksum is refused and leaves nothing behind.
    link.send(&Frame::Message(Message::File {
        id: 5,
        name: "kaputt.bin".into(),
        size: 3,
    }))
    .unwrap();
    link.send(&Frame::Chunk {
        transfer: 5,
        data: vec![1, 2, 3],
    })
    .unwrap();
    link.send(&Frame::Message(Message::FileEnd {
        id: 5,
        sha256: "00".repeat(32),
    }))
    .unwrap();
    assert!(matches!(
        incoming.frame().unwrap(),
        Frame::Message(Message::FileErr { id: 5, .. })
    ));
    let names: Vec<_> = std::fs::read_dir(dir.join("Downloads/StarSync"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "only the good file is there: {names:?}");

    // A file to the phone: the phone gets it whole and says so.
    let outgoing = dir.join("für das Telefon.txt");
    std::fs::write(&outgoing, b"Hallo Telefon").unwrap();
    let request =
        serde_json::json!({"cmd": "send", "serial": SERIAL, "paths": [outgoing]}).to_string();
    assert!(ask(&socket, &request).unwrap().ok);
    let Frame::Message(Message::File { id, name, size }) = incoming.frame().unwrap() else {
        panic!("no file announced");
    };
    assert_eq!((name.as_str(), size), ("für das Telefon.txt", 13));
    let mut got = Vec::new();
    let sum = loop {
        match incoming.frame().unwrap() {
            Frame::Chunk { transfer, data } if transfer == id => got.extend(data),
            Frame::Message(Message::FileEnd { id: end, sha256 }) if end == id => break sha256,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!(got, b"Hallo Telefon");
    assert_eq!(
        sum,
        starsync_core::identity::hex(&sha2::Sha256::digest(&got))
    );
    link.send(&Frame::Message(Message::FileOk { id })).unwrap();
    let state = wait_for(&socket, "the file marked as arrived", |s| {
        s.devices.first().is_some_and(|d| {
            d.transfers
                .iter()
                .any(|t| t.outgoing && t.good == Some(true))
        })
    });
    let incoming_ok = state.devices[0]
        .transfers
        .iter()
        .filter(|t| !t.outgoing)
        .map(|t| t.good)
        .collect::<Vec<_>>();
    assert_eq!(
        incoming_ok,
        [Some(true), Some(false)],
        "one arrived, one was refused"
    );

    // The phone goes away.
    link.close();
    wait_for(&socket, "not connected any more", |s| {
        s.devices
            .first()
            .is_none_or(|d| d.status == Status::Offline && d.battery.is_none())
    });
    drop(bluez);
    let _ = std::fs::remove_dir_all(dir);
}
