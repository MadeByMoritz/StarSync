// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The main window: the phones the service knows and what can be done
//! with each. It shows the state of the service and rebuilds itself when
//! that changes; everything it does is a request to the service.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use orbit_i18n::tr;
use orbit_kit::{
    geom::{Insets, Size},
    layout::{CrossAlign, Flex, Wrap},
    wayland::{Error, Runtime, Sender, Window, WindowDesc},
    widgets::{Button, ButtonKind, CheckBox, Label, LabelStyle},
    Action, ActionKind, App, WidgetId,
};
use starsync_core::ipc::{self, Device, Request, State, Status};

const APP_ID: &str = "pinkstaros-starsync";

enum Event {
    /// The service told its state; `None` when it does not answer.
    State(Option<State>),
    /// The file chosen for the phone with this serial number.
    Picked(String, Option<PathBuf>),
}

/// What a button does.
#[derive(Clone)]
enum Do {
    Ask(Request),
    Mirror(String, String),
    PickFile(String),
}

struct Ui {
    window: Window,
    state: Option<State>,
    buttons: Rc<RefCell<Vec<(WidgetId, Do)>>>,
    checks: Rc<RefCell<Vec<(WidgetId, &'static str)>>>,
}

fn app_file() -> PathBuf {
    std::env::var_os("STARSYNC_APK")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/share/starsync/starsync.apk"))
}

fn status_text(d: &Device) -> String {
    match d.status {
        Status::Unauthorized => {
            tr("Am Telefon USB-Debugging für diesen Rechner zulassen.").to_owned()
        }
        Status::Offline => tr("Nicht verbunden").to_owned(),
        Status::NoApp => tr("Die App von StarSync ist nicht auf dem Telefon.").to_owned(),
        Status::Starting => tr("Verbindet …").to_owned(),
        Status::Unpaired => match (d.wanted, d.offered) {
            (true, _) => tr("Jetzt am Telefon bestätigen.").to_owned(),
            (false, true) => tr("Das Telefon möchte koppeln.").to_owned(),
            _ => tr("Noch nicht gekoppelt").to_owned(),
        },
        Status::Paired => match d.battery {
            Some(level) if d.charging => format!(
                "{} · {} {level} %, {}",
                tr("Gekoppelt"),
                tr("Akku"),
                tr("lädt")
            ),
            Some(level) => format!("{} · {} {level} %", tr("Gekoppelt"), tr("Akku")),
            None => tr("Gekoppelt").to_owned(),
        },
    }
}

fn device(app: &mut App, col: WidgetId, d: &Device, buttons: &mut Vec<(WidgetId, Do)>) {
    let gap = app.theme().metrics.spacing;
    let name = if d.name.is_empty() { &d.model } else { &d.name };
    let title = if name.is_empty() { &d.serial } else { name };
    app.add_child(col, Label::new(title).style(LabelStyle::Heading));
    let bluetooth = d.transport == "bluetooth";
    let mut status = status_text(d);
    if bluetooth {
        status = format!("Bluetooth · {status}");
    }
    app.add_child(col, Label::paragraph(&status).style(LabelStyle::Dim));
    let serial = || d.serial.clone();
    let mut add = |app: &mut App, row: WidgetId, label: &str, strong: bool, what: Do| {
        // The screen of the phone needs the cable.
        if bluetooth && matches!(what, Do::Mirror(..)) {
            return;
        }
        let kind = if strong {
            ButtonKind::Default
        } else {
            ButtonKind::Normal
        };
        buttons.push((app.add_child(row, Button::new(label).kind(kind)), what));
    };
    match d.status {
        Status::Unpaired => {
            if d.code.len() == 6 {
                let code = format!("{} {}", &d.code[..3], &d.code[3..]);
                app.add_child(col, Label::new(&code).style(LabelStyle::Heading));
                app.add_child(
                    col,
                    Label::paragraph(tr("Nur koppeln, wenn das Telefon denselben Code zeigt."))
                        .style(LabelStyle::Dim),
                );
            }
            let row = app.add_child(col, Wrap::new().spacing(gap));
            if !d.wanted {
                add(
                    app,
                    row,
                    tr("&Koppeln"),
                    true,
                    Do::Ask(Request::Pair { serial: serial() }),
                );
            }
            if d.wanted || d.offered {
                add(
                    app,
                    row,
                    tr("&Ablehnen"),
                    false,
                    Do::Ask(Request::Unpair { serial: serial() }),
                );
            }
        }
        Status::Paired => {
            let row = app.add_child(col, Wrap::new().spacing(gap));
            add(
                app,
                row,
                tr("&Bildschirm zeigen"),
                true,
                Do::Mirror(serial(), title.clone()),
            );
            add(
                app,
                row,
                tr("&Datei senden …"),
                false,
                Do::PickFile(serial()),
            );
            add(
                app,
                row,
                tr("Telefon &suchen"),
                false,
                Do::Ask(Request::Ring {
                    serial: serial(),
                    on: true,
                }),
            );
            add(
                app,
                row,
                tr("Suche &beenden"),
                false,
                Do::Ask(Request::Ring {
                    serial: serial(),
                    on: false,
                }),
            );
            add(
                app,
                row,
                tr("&Entkoppeln"),
                false,
                Do::Ask(Request::Unpair { serial: serial() }),
            );
            for t in d.transfers.iter().rev().take(3) {
                let arrow = if t.outgoing { "→" } else { "←" };
                let end = match t.good {
                    None if t.size > 0 => {
                        format!("{} %", t.done.saturating_mul(100) / t.size as u64)
                    }
                    None => "…".to_owned(),
                    Some(true) => tr("angekommen").to_owned(),
                    Some(false) => tr("fehlgeschlagen").to_owned(),
                };
                app.add_child(
                    col,
                    Label::new(&format!("{arrow} {} · {end}", t.name)).style(LabelStyle::Dim),
                );
            }
        }
        Status::NoApp => {
            let row = app.add_child(col, Wrap::new().spacing(gap));
            add(
                app,
                row,
                tr("App &installieren"),
                true,
                Do::Ask(Request::Install { serial: serial() }),
            );
            add(
                app,
                row,
                tr("&Bildschirm zeigen"),
                false,
                Do::Mirror(serial(), title.clone()),
            );
        }
        Status::Starting | Status::Offline => {
            let row = app.add_child(col, Wrap::new().spacing(gap));
            add(
                app,
                row,
                tr("&Bildschirm zeigen"),
                false,
                Do::Mirror(serial(), title.clone()),
            );
        }
        Status::Unauthorized => {}
    }
}

fn build(
    app: &mut App,
    state: Option<&State>,
    buttons: &mut Vec<(WidgetId, Do)>,
    checks: &mut Vec<(WidgetId, &'static str)>,
) {
    let gap = app.theme().metrics.spacing;
    if let Some(old) = app.root() {
        app.remove(old);
    }
    let root = app.add(
        Flex::column()
            .spacing(gap)
            .padding(Insets::all(gap * 2.))
            .cross(CrossAlign::Stretch),
    );
    match state {
        None => {
            app.add_child(
                root,
                Label::new(tr("Der Dienst von StarSync läuft nicht.")).style(LabelStyle::Heading),
            );
            app.add_child(
                root,
                Label::paragraph(tr(
                    "Er startet mit der Anmeldung; dieses Fenster startet ihn sonst selbst.",
                ))
                .style(LabelStyle::Dim),
            );
        }
        Some(state) => {
            if !state.adb {
                app.add_child(
                    root,
                    Label::paragraph(tr("Die Debugging-Brücke (adb) fehlt; ohne sie findet StarSync kein Telefon am Kabel.")),
                );
            }
            if state.devices.is_empty() {
                app.add_child(
                    root,
                    Label::new(tr("Kein Telefon angeschlossen")).style(LabelStyle::Heading),
                );
                app.add_child(
                    root,
                    Label::paragraph(tr(
                        "Das Telefon per USB anschließen. In seinen Entwickleroptionen muss USB-Debugging eingeschaltet sein; beim ersten Mal fragt das Telefon, ob es diesem Rechner traut.",
                    ))
                    .style(LabelStyle::Dim),
                );
            }
            for d in &state.devices {
                let col = app.add_child(
                    root,
                    Flex::column().spacing(gap / 2.).cross(CrossAlign::Stretch),
                );
                device(app, col, d, buttons);
            }
            for k in &state.known {
                if state.devices.iter().any(|d| d.fingerprint == k.fingerprint) {
                    continue;
                }
                let row = app.add_child(root, Flex::row().spacing(gap).cross(CrossAlign::Center));
                let label = app.add_child(
                    row,
                    Label::new(&format!(
                        "{} · {}",
                        k.name,
                        tr("gekoppelt, nicht angeschlossen")
                    )),
                );
                app.update_props(label, |p| p.flex = 1.);
                let forget = app.add_child(row, Button::new(tr("Vergessen")));
                buttons.push((
                    forget,
                    Do::Ask(Request::Forget {
                        fingerprint: k.fingerprint.clone(),
                    }),
                ));
            }
            let foot = app.add_child(
                root,
                Flex::column().spacing(gap / 2.).cross(CrossAlign::Stretch),
            );
            app.add_child(
                foot,
                Label::new(tr("Was zwischen Telefon und Rechner geht")).style(LabelStyle::Bold),
            );
            for (name, label, on) in [
                (
                    "notifications",
                    tr("Be&nachrichtigungen des Telefons zeigen"),
                    state.settings.notifications,
                ),
                (
                    "clipboard",
                    tr("&Zwischenablage teilen"),
                    state.settings.clipboard,
                ),
                (
                    "files",
                    tr("Dateien vom &Telefon annehmen"),
                    state.settings.files,
                ),
                (
                    "media",
                    tr("&Wiedergabe am Rechner vom Telefon steuern"),
                    state.settings.media,
                ),
            ] {
                checks.push((app.add_child(foot, CheckBox::new(label).checked(on)), name));
            }
        }
    }
    app.set_root(root);
}

impl Ui {
    fn show(&mut self, rt: &mut Runtime) {
        let (mut buttons, mut checks) = (Vec::new(), Vec::new());
        if let Some(app) = rt.ui(self.window) {
            build(app, self.state.as_ref(), &mut buttons, &mut checks);
        }
        *self.buttons.borrow_mut() = buttons;
        *self.checks.borrow_mut() = checks;
    }

    fn handle(&mut self, rt: &mut Runtime, e: Event) {
        match e {
            Event::State(state) => {
                if state != self.state {
                    self.state = state;
                    self.show(rt);
                }
            }
            Event::Picked(serial, Some(path)) => {
                let _ = ipc::ask(&Request::Send {
                    serial,
                    paths: vec![path],
                });
            }
            Event::Picked(_, None) => {}
        }
    }
}

/// Follows the service, also across its restarts.
fn follow(tx: Sender<Event>) {
    std::thread::spawn(move || loop {
        let _ = ipc::watch(|state| tx.send(Event::State(Some(state))));
        if !tx.send(Event::State(None)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    });
}

pub fn install(rt: &mut Runtime) -> Result<(), Error> {
    let state = Rc::new(RefCell::new(None::<Ui>));
    let handler = state.clone();
    let tx = rt.channel(move |rt, e| {
        if let Some(ui) = handler.borrow_mut().as_mut() {
            ui.handle(rt, e);
        }
    })?;
    let mut desc = WindowDesc::toplevel("StarSync", APP_ID, Size::new(560., 520.));
    desc.min_size = Some(Size::new(420., 320.));
    let buttons = Rc::new(RefCell::new(Vec::new()));
    let checks = Rc::new(RefCell::new(Vec::new()));
    let (mut b, mut c) = (Vec::new(), Vec::new());
    let window = rt.open_window(desc, |app| build(app, None, &mut b, &mut c))?;
    let mut ui = Ui {
        window,
        state: None,
        buttons: buttons.clone(),
        checks: checks.clone(),
    };
    // The first answer may be there at once. If nobody answers, the
    // service is started here: right after the installation, for one,
    // the session has not done so yet.
    ui.state = ipc::ask(&Request::State).ok().and_then(|r| r.state);
    if ui.state.is_none() {
        let _ = std::process::Command::new("starsyncd")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    ui.show(rt);
    *state.borrow_mut() = Some(ui);
    follow(tx.clone());
    rt.on_action(window, move |rt, a: Action| match a.kind {
        ActionKind::Clicked => {
            let what = buttons
                .borrow()
                .iter()
                .find(|(id, _)| *id == a.source)
                .map(|(_, d)| d.clone());
            match what {
                Some(Do::Ask(request)) => {
                    // Answers come as a new state; nothing waits here.
                    let _ = rt.spawn(move || ipc::ask(&request).is_ok(), |_, _| {});
                }
                Some(Do::Mirror(serial, name)) => {
                    let _ = crate::mirror::open(rt, &serial, &name, app_file());
                }
                Some(Do::PickFile(serial)) => {
                    let tx = tx.clone();
                    let _ = rt.spawn(
                        || {
                            orbit_picker::file(
                                tr("Datei für das Telefon"),
                                tr("Alle Dateien"),
                                &["*"],
                            )
                            .unwrap_or(None)
                        },
                        move |_, path| {
                            tx.send(Event::Picked(serial, path));
                        },
                    );
                }
                None => {}
            }
        }
        ActionKind::Toggled(on) => {
            let name = checks
                .borrow()
                .iter()
                .find(|(id, _)| *id == a.source)
                .map(|(_, n)| *n);
            if let Some(name) = name {
                let request = Request::Set {
                    name: name.to_owned(),
                    on,
                };
                let _ = rt.spawn(move || ipc::ask(&request).is_ok(), |_, _| {});
            }
        }
        _ => {}
    });
    Ok(())
}
