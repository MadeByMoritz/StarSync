// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! StarSync in the bar of the desktop: a symbol of its own (after the
//! StatusNotifierItem specification) while a paired phone is connected,
//! with the charge of the phone on it and a menu for what is done most:
//! show its screen, send it a file, make it ring.
//!
//! The service only says what there is; the bar draws it. A desktop
//! without such a bar simply shows nothing.

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use starsync_core::ipc::{Device, State, Status};
use starsync_core::proto::Message;
use zbus::{
    interface, object_server::SignalEmitter, Connection, OwnedObjectPath, OwnedVariant, Structure,
    Variant,
};

use crate::hub::{lock, Hub};
use crate::text::t;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
/// The window of StarSync.
const WINDOW: &str = "starsync";

/// Pixmaps as they go over the bus: width, height, ARGB bytes.
type Pixmaps = Vec<(i32, i32, Vec<u8>)>;
/// One node of the menu: number, properties, children.
type Node = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);

/// A line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// The phone and its charge, not to be clicked.
    Phone(String),
    Mirror(String),
    Send(String),
    Ring(String),
    Separator,
    Open,
}

fn name_of(d: &Device) -> &str {
    [&d.name, &d.model, &d.serial]
        .into_iter()
        .find(|s| !s.is_empty())
        .map_or("", String::as_str)
}

/// The phone with its charge: `Mi 9T Pro · 80 %`.
fn phone_line(d: &Device) -> String {
    match d.battery {
        Some(level) if d.charging => {
            format!("{} · {level} % · {}", name_of(d), t("lädt", "charging"))
        }
        Some(level) => format!("{} · {level} %", name_of(d)),
        None => name_of(d).to_owned(),
    }
}

/// The phones that are connected and paired.
fn phones(state: &State) -> Vec<&Device> {
    state
        .devices
        .iter()
        .filter(|d| d.status == Status::Paired)
        .collect()
}

/// The menu for a state of the service.
pub fn entries(state: &State) -> Vec<Entry> {
    let mut out = Vec::new();
    for d in phones(state) {
        out.push(Entry::Phone(phone_line(d)));
        // The screen of the phone needs the cable.
        if d.transport != "bluetooth" {
            out.push(Entry::Mirror(d.serial.clone()));
        }
        out.push(Entry::Send(d.serial.clone()));
        out.push(Entry::Ring(d.serial.clone()));
        out.push(Entry::Separator);
    }
    out.push(Entry::Open);
    out
}

/// What the symbol says when the pointer rests on it.
pub fn tooltip(state: &State) -> String {
    let lines: Vec<String> = phones(state).into_iter().map(phone_line).collect();
    if lines.is_empty() {
        t("Kein Telefon verbunden", "No phone connected").to_owned()
    } else {
        lines.join("\n")
    }
}

fn label(entry: &Entry) -> String {
    match entry {
        // An underscore marks the key of a line; a name keeps its own.
        Entry::Phone(line) => line.replace('_', "__"),
        Entry::Mirror(_) => t("_Bildschirm zeigen", "Show _screen").to_owned(),
        Entry::Send(_) => t("_Datei senden …", "Send a _file …").to_owned(),
        Entry::Ring(_) => t("Telefon _suchen", "_Find the phone").to_owned(),
        Entry::Open => t("StarSync _öffnen", "_Open StarSync").to_owned(),
        Entry::Separator => String::new(),
    }
}

/// What the bar is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct View {
    entries: Vec<Entry>,
    tip: String,
    active: bool,
}

impl View {
    fn of(state: &State) -> View {
        View {
            entries: entries(state),
            tip: tooltip(state),
            active: !phones(state).is_empty(),
        }
    }
}

#[derive(Default)]
struct Shared {
    view: View,
    /// Counts the menus there were, as dbusmenu wants it.
    revision: u32,
    /// The menu as it was handed out last: a click means a line of this.
    shown: Vec<Entry>,
}

fn open(args: &[&str]) {
    let started = Command::new(WINDOW)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Err(e) = started {
        eprintln!("starsyncd: {WINDOW}: {e}");
    }
}

struct Item {
    shared: Arc<Mutex<Shared>>,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn id(&self) -> String {
        "starsync".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        "StarSync".into()
    }
    #[zbus(property)]
    fn category(&self) -> String {
        "Hardware".into()
    }
    /// Without a phone the symbol steps back: bars hide passive ones.
    #[zbus(property)]
    fn status(&self) -> String {
        if lock(&self.shared).view.active {
            "Active".into()
        } else {
            "Passive".into()
        }
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        "phone".into()
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        (
            String::new(),
            Vec::new(),
            "StarSync".into(),
            lock(&self.shared).view.tip.clone(),
        )
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).unwrap_or_default()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    fn activate(&self, _x: i32, _y: i32) {
        open(&[]);
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        open(&[]);
    }
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: String) {}
    #[zbus(signal)]
    async fn new_tool_tip(e: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_status(e: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

struct Menu {
    shared: Arc<Mutex<Shared>>,
    hub: Arc<Hub>,
}

fn owned(value: Variant<'static>) -> Option<OwnedVariant> {
    OwnedVariant::try_from(value).ok()
}

fn properties(entry: &Entry) -> HashMap<String, Variant<'static>> {
    let mut props = HashMap::new();
    match entry {
        Entry::Separator => {
            props.insert("type".to_owned(), Variant::from("separator"));
        }
        other => {
            props.insert("label".to_owned(), Variant::from(label(other)));
            if matches!(other, Entry::Phone(_)) {
                props.insert("enabled".to_owned(), Variant::from(false));
            }
        }
    }
    props
}

impl Menu {
    fn act(&self, entry: &Entry) {
        match entry {
            Entry::Mirror(serial) => open(&["--mirror", serial]),
            Entry::Send(serial) => open(&["--send", serial]),
            Entry::Ring(serial) => {
                self.hub.send(serial, Message::Ring { on: true });
            }
            Entry::Open => open(&[]),
            Entry::Phone(_) | Entry::Separator => {}
        }
    }
}

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(&self, _parent: i32, _depth: i32, _props: Vec<String>) -> (u32, Node) {
        let mut shared = lock(&self.shared);
        shared.shown = shared.view.entries.clone();
        let children = shared
            .shown
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let node = Structure::builder()
                    .add_field(i as i32 + 1)
                    .add_field(properties(entry))
                    .add_field(Vec::<Variant<'static>>::new())
                    .build()
                    .ok()?;
                owned(Variant::Structure(node))
            })
            .collect();
        let mut props = HashMap::new();
        if let Some(v) = owned(Variant::from("submenu")) {
            props.insert("children-display".to_owned(), v);
        }
        (shared.revision, (0, props, children))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedVariant>)> {
        let shared = lock(&self.shared);
        ids.into_iter()
            .filter_map(|id| {
                let entry = shared
                    .shown
                    .get(usize::try_from(id).ok()?.checked_sub(1)?)?;
                let props = properties(entry)
                    .into_iter()
                    .filter_map(|(k, v)| Some((k, owned(v)?)))
                    .collect();
                Some((id, props))
            })
            .collect()
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedVariant, _timestamp: u32) {
        if event_id != "clicked" {
            return;
        }
        let entry = usize::try_from(id)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| lock(&self.shared).shown.get(i).cloned());
        if let Some(entry) = entry {
            self.act(&entry);
        }
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "normal".into()
    }
    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".into()
    }
    #[zbus(signal)]
    async fn layout_updated(e: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
}

/// The unique name of the program that keeps the list of symbols, if one
/// runs.
async fn watcher(conn: &Connection) -> Option<String> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetNameOwner",
            &WATCHER,
        )
        .await
        .ok()?;
    reply.body().deserialize::<String>().ok()
}

/// Shows StarSync in the bar for as long as the service runs. Returns at
/// once when the session has no bus.
pub fn run(hub: &Arc<Hub>) {
    let shared = Arc::new(Mutex::new(Shared {
        view: View::of(&hub.state()),
        revision: 1,
        shown: Vec::new(),
    }));
    let served = zbus::block_on(async {
        let conn = Connection::session().await?;
        conn.object_server()
            .at(
                ITEM_PATH,
                Item {
                    shared: Arc::clone(&shared),
                },
            )
            .await?;
        conn.object_server()
            .at(
                MENU_PATH,
                Menu {
                    shared: Arc::clone(&shared),
                    hub: Arc::clone(hub),
                },
            )
            .await?;
        zbus::Result::Ok(conn)
    });
    let Ok(conn) = served else {
        return;
    };
    let (tx, changes) = mpsc::channel();
    hub.watch(tx);
    // The bar may start after the service, or start again: the symbol is
    // announced to every new keeper of the list.
    let mut announced_to: Option<String> = None;
    loop {
        let keeper = zbus::block_on(watcher(&conn));
        if keeper.is_some() && keeper != announced_to {
            let asked = zbus::block_on(conn.call_method(
                Some(WATCHER),
                WATCHER_PATH,
                Some(WATCHER),
                "RegisterStatusNotifierItem",
                &ITEM_PATH,
            ));
            if asked.is_ok() {
                announced_to = keeper;
            }
        } else if keeper.is_none() {
            announced_to = None;
        }
        match changes.recv_timeout(Duration::from_secs(5)) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Several changes in a row are one new picture.
        while changes.try_recv().is_ok() {}
        let view = View::of(&hub.state());
        let (status_changed, revision) = {
            let mut s = lock(&shared);
            if s.view == view {
                continue;
            }
            let status_changed = s.view.active != view.active;
            s.view = view.clone();
            s.revision += 1;
            (status_changed, s.revision)
        };
        zbus::block_on(async {
            let server = conn.object_server();
            if let Ok(item) = server.interface::<_, Item>(ITEM_PATH).await {
                let e = item.signal_emitter();
                let _ = Item::new_tool_tip(e).await;
                if status_changed {
                    let status = if view.active { "Active" } else { "Passive" };
                    let _ = Item::new_status(e, status).await;
                }
            }
            if let Ok(menu) = server.interface::<_, Menu>(MENU_PATH).await {
                let _ = Menu::layout_updated(menu.signal_emitter(), revision, 0).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(name: &str, transport: &str, battery: Option<u8>, status: Status) -> Device {
        Device {
            serial: format!("serial-{name}"),
            transport: transport.into(),
            name: name.into(),
            status,
            battery,
            ..Device::default()
        }
    }

    #[test]
    fn the_menu_offers_what_a_connection_can_do() {
        let state = State {
            devices: vec![
                phone("Mi 9T Pro", "usb", Some(80), Status::Paired),
                phone("Altes", "bluetooth", None, Status::Paired),
                phone("Fremdes", "usb", Some(50), Status::Unpaired),
            ],
            ..State::default()
        };
        assert_eq!(
            entries(&state),
            vec![
                Entry::Phone("Mi 9T Pro · 80 %".into()),
                Entry::Mirror("serial-Mi 9T Pro".into()),
                Entry::Send("serial-Mi 9T Pro".into()),
                Entry::Ring("serial-Mi 9T Pro".into()),
                Entry::Separator,
                // Over Bluetooth the screen is not offered.
                Entry::Phone("Altes".into()),
                Entry::Send("serial-Altes".into()),
                Entry::Ring("serial-Altes".into()),
                Entry::Separator,
                Entry::Open,
            ]
        );
        assert_eq!(tooltip(&state), "Mi 9T Pro · 80 %\nAltes");
        assert!(View::of(&state).active);
    }

    #[test]
    fn without_a_paired_phone_the_symbol_steps_back() {
        let state = State {
            devices: vec![phone("Fremdes", "usb", Some(50), Status::Unpaired)],
            ..State::default()
        };
        assert_eq!(entries(&state), vec![Entry::Open]);
        assert!(!View::of(&state).active);
        assert!(!tooltip(&state).is_empty());
    }

    #[test]
    fn a_name_with_an_underscore_stays_whole_in_the_menu() {
        assert_eq!(
            label(&Entry::Phone("sdk_gphone · 100 %".into())),
            "sdk__gphone · 100 %"
        );
        assert!(properties(&Entry::Separator).contains_key("type"));
        assert!(properties(&Entry::Phone("x".into())).contains_key("enabled"));
    }
}
