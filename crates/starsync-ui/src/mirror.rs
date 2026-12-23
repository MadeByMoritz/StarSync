// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The window that shows the screen of the phone and passes on what mouse
//! and keyboard do in it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use orbit_i18n::{mark, tr};
use orbit_kit::{
    event::{KeyEvent, Keysym, MouseButton, ScrollDelta},
    geom::{Insets, Point, Rect, Size},
    layout::{CrossAlign, Flex, MainAlign},
    painter::{Align, Painter},
    text::FontSpec,
    theme::Rgba,
    tiny_skia::{IntSize, Pixmap},
    wayland::{video::VideoPlane, Error, Runtime, Window, WindowDesc},
    widget::{PaintCx, Response, Widget, WidgetEvent},
    widgets::{label::wrap, Button, Label, LabelStyle},
    Action, ActionKind, App, Cx, WidgetId,
};
use starsync_mirror::decode::Picture;
use starsync_mirror::wire::{self, Command, Touch};
use starsync_mirror::{Control, Event, Options};

const APP_ID: &str = "pinkstaros-starsync";

/// What the widget and the window share.
#[derive(Default)]
struct Shared {
    control: Option<Control>,
    /// Size of the picture the phone sends.
    size: (u32, u32),
    /// Where the widget is in the window.
    rect: Rect,
    pressed: bool,
    /// The newest picture, for windows without a video plane.
    still: Option<Arc<Pixmap>>,
    /// What the phone says about itself; none until it has said it.
    phone: Option<Phone>,
    /// The newest picture is black all over.
    dark: bool,
    /// Characters typed while the page for the PIN is hidden.
    typed: usize,
}

/// What the phone reports about itself.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Phone {
    locked: bool,
    awake: bool,
}

/// Why the picture is black, when the phone itself says why.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Veil {
    /// Its screen is off.
    Asleep,
    /// It is locked and asks for PIN, pattern or password. Android keeps
    /// that page out of every copy of the screen a program without the
    /// rights of the system makes.
    Locked,
}

/// The veil for a picture that is black or not, on a phone in that state.
fn veil(dark: bool, phone: Option<Phone>) -> Option<Veil> {
    match (dark, phone?) {
        (false, _) => None,
        (true, Phone { awake: false, .. }) => Some(Veil::Asleep),
        (true, Phone { locked: true, .. }) => Some(Veil::Locked),
        (true, _) => None,
    }
}

/// Whether a picture (blue, green, red, one more byte) is black all over.
/// Looks at a grid of points; what the encoder leaves of black still
/// counts.
fn is_dark(p: &Picture) -> bool {
    let (w, h) = (p.width as usize, p.height as usize);
    if w == 0 || h == 0 || p.data.len() < w * h * 4 {
        return false;
    }
    const GRID: usize = 40;
    (0..GRID).all(|row| {
        let y = (row * 2 + 1) * h / (GRID * 2);
        (0..GRID).all(|col| {
            let x = (col * 2 + 1) * w / (GRID * 2);
            let at = (y * w + x) * 4;
            p.data[at..at + 3].iter().all(|c| *c < 28)
        })
    })
}

impl Shared {
    fn veil(&self) -> Option<Veil> {
        veil(self.dark, self.phone)
    }

    fn send(&self, packet: Vec<u8>) {
        if let Some(c) = &self.control {
            c.send(&packet);
        }
    }

    /// The part of the widget the picture covers.
    fn picture_rect(&self) -> Option<(Rect, f32)> {
        let (w, h) = self.size;
        if w == 0 || h == 0 || self.rect.w <= 0. || self.rect.h <= 0. {
            return None;
        }
        let scale = (self.rect.w / w as f32).min(self.rect.h / h as f32);
        let (vw, vh) = (w as f32 * scale, h as f32 * scale);
        Some((
            Rect::new(
                self.rect.x + (self.rect.w - vw) / 2.,
                self.rect.y + (self.rect.h - vh) / 2.,
                vw,
                vh,
            ),
            scale,
        ))
    }

    /// A point of the window as a point of the picture.
    fn to_picture(&self, pos: Point) -> Option<(u16, u16)> {
        let (r, scale) = self.picture_rect()?;
        let x = ((pos.x - r.x) / scale)
            .round()
            .clamp(0., self.size.0 as f32 - 1.);
        let y = ((pos.y - r.y) / scale)
            .round()
            .clamp(0., self.size.1 as f32 - 1.);
        Some((x as u16, y as u16))
    }
}

struct PhoneView(Rc<RefCell<Shared>>);

/// The number Android gives a key, for keys that type nothing.
fn android_key(k: Keysym) -> Option<u32> {
    Some(match k {
        Keysym::RETURN | Keysym::KP_ENTER => 66,
        Keysym::BACKSPACE => 67,
        Keysym::TAB => 61,
        Keysym::ESCAPE => 111,
        Keysym::DELETE => 112,
        Keysym::UP => 19,
        Keysym::DOWN => 20,
        Keysym::LEFT => 21,
        Keysym::RIGHT => 22,
        Keysym::HOME => 122,
        Keysym::END => 123,
        Keysym::PAGE_UP => 92,
        Keysym::PAGE_DOWN => 93,
        _ => return None,
    })
}

impl PhoneView {
    fn key(&self, e: &KeyEvent) -> Response {
        let s = self.0.borrow();
        let (ctrl, shift) = (e.mods.ctrl, e.mods.shift);
        // What Android calls the modifiers that are held.
        let meta = if ctrl { 0x1000 } else { 0 } | if shift { 0x1 } else { 0 };
        if e.pressed && s.veil() == Some(Veil::Asleep) {
            // The key that wakes the phone is not typed into it.
            s.send(wire::command(Command::Wake));
            return Response::Handled;
        }
        if let Some(code) = android_key(e.keysym) {
            s.send(wire::key(e.pressed, code, meta, 0));
            return Response::Handled;
        }
        if !e.pressed {
            return Response::Ignored;
        }
        // Ctrl with a letter is a command of the app on the phone (copy,
        // paste, select all), not text.
        let letter = char::from_u32(e.keysym.0).filter(char::is_ascii_alphabetic);
        if let (true, Some(c)) = (ctrl, letter) {
            let code = 29 + u32::from(c.to_ascii_lowercase() as u8 - b'a');
            s.send(wire::key(true, code, meta, 0));
            s.send(wire::key(false, code, meta, 0));
            return Response::Handled;
        }
        match e
            .text
            .as_deref()
            .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        {
            Some(text) if !ctrl && !e.mods.alt => {
                s.send(wire::text(text));
                Response::Handled
            }
            _ => Response::Ignored,
        }
    }
}

impl Widget for PhoneView {
    fn measure(&mut self, _cx: &mut Cx<'_>, avail: Size) -> Size {
        Size::new(
            if avail.w.is_finite() { avail.w } else { 360. },
            if avail.h.is_finite() { avail.h } else { 800. },
        )
    }

    fn layout(&mut self, _cx: &mut Cx<'_>, rect: Rect) {
        self.0.borrow_mut().rect = rect;
    }

    fn paint(&mut self, p: &mut Painter<'_>, cx: &PaintCx) {
        p.fill_rect(cx.rect, Rgba::rgb(0x0B, 0x0B, 0x0F));
        let s = self.0.borrow();
        match (s.veil(), s.picture_rect()) {
            (Some(veil), _) => explain(p, cx.rect, veil, s.typed),
            (None, Some((r, _))) => {
                if let Some(still) = &s.still {
                    p.image(r, still, 1.0);
                }
            }
            _ => {}
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut Cx<'_>, event: WidgetEvent) -> Response {
        match event {
            WidgetEvent::Press { pos, button, .. } => {
                cx.request_focus();
                let mut s = self.0.borrow_mut();
                if s.veil() == Some(Veil::Asleep) {
                    s.send(wire::command(Command::Wake));
                    return Response::Handled;
                }
                let (w, h) = (s.size.0 as u16, s.size.1 as u16);
                match (button, s.to_picture(pos)) {
                    (MouseButton::Left, Some((x, y))) => {
                        s.pressed = true;
                        s.send(wire::touch(Touch::Down, 0, x, y, w, h));
                        Response::Capture
                    }
                    (MouseButton::Right, _) => {
                        s.send(wire::command(Command::Back));
                        Response::Handled
                    }
                    (MouseButton::Middle, _) => {
                        s.send(wire::command(Command::Home));
                        Response::Handled
                    }
                    _ => Response::Ignored,
                }
            }
            WidgetEvent::PointerMove(pos) => {
                let s = self.0.borrow();
                if let (true, Some((x, y))) = (s.pressed, s.to_picture(pos)) {
                    s.send(wire::touch(
                        Touch::Move,
                        0,
                        x,
                        y,
                        s.size.0 as u16,
                        s.size.1 as u16,
                    ));
                }
                Response::Handled
            }
            WidgetEvent::Release {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let mut s = self.0.borrow_mut();
                if s.pressed {
                    s.pressed = false;
                    let (x, y) = s.to_picture(pos).unwrap_or_default();
                    s.send(wire::touch(
                        Touch::Up,
                        0,
                        x,
                        y,
                        s.size.0 as u16,
                        s.size.1 as u16,
                    ));
                }
                Response::Handled
            }
            WidgetEvent::Scroll { pos, delta } => {
                let s = self.0.borrow();
                // A notch of the wheel is 120; Android counts upwards.
                let (dx, dy) = match delta {
                    ScrollDelta::Lines { x, y } => (x * 120., -y * 120.),
                    ScrollDelta::Pixels { x, y } => (x * 2.5, -y * 2.5),
                };
                if let Some((x, y)) = s.to_picture(pos) {
                    s.send(wire::scroll(
                        x,
                        y,
                        s.size.0 as u16,
                        s.size.1 as u16,
                        dx as i16,
                        dy as i16,
                    ));
                }
                Response::Handled
            }
            WidgetEvent::Key(e) => {
                let answer = self.key(&e);
                let mut s = self.0.borrow_mut();
                if e.pressed && s.veil() == Some(Veil::Locked) {
                    // Nothing of the PIN is kept, only how much was typed.
                    let before = s.typed;
                    s.typed = match e.keysym {
                        Keysym::BACKSPACE => s.typed.saturating_sub(1),
                        Keysym::RETURN | Keysym::KP_ENTER | Keysym::ESCAPE => 0,
                        _ if answer == Response::Handled && android_key(e.keysym).is_none() => {
                            s.typed + e.text.as_deref().map_or(0, |t| t.chars().count())
                        }
                        _ => s.typed,
                    };
                    if s.typed != before {
                        cx.request_paint();
                    }
                }
                answer
            }
            WidgetEvent::FocusOut => {
                let mut s = self.0.borrow_mut();
                if s.pressed {
                    s.pressed = false;
                    s.send(wire::touch(Touch::Cancel, 0, 0, 0, 1, 1));
                }
                Response::Ignored
            }
            _ => Response::Ignored,
        }
    }
}

/// Says in place of a black picture why it is black and what still works.
fn explain(p: &mut Painter<'_>, area: Rect, veil: Veil, typed: usize) {
    let (title, body): (&str, &[&str]) = match veil {
        Veil::Asleep => (
            tr("Der Bildschirm des Telefons ist aus"),
            &[tr("Ein Klick oder eine Taste weckt es.")],
        ),
        Veil::Locked => (
            tr("Das Telefon ist gesperrt"),
            &[
                tr("Android zeigt die Seite zum Entsperren nur auf dem Telefon selbst, nie in einer Kopie des Bildschirms."),
                tr("PIN oder Passwort hier auf der Tastatur tippen, dann Enter. Die Ziffern kommen richtig an, auch wenn das Telefon sein Nummernfeld mischt."),
            ],
        ),
    };
    let fonts = p.theme().fonts.clone();
    let (white, dim) = (Rgba::rgb(0xF2, 0xF2, 0xF5), Rgba::rgb(0xA8, 0xA8, 0xB4));
    let width = (area.w - 32.).clamp(80., 420.);
    let mut lines: Vec<(String, FontSpec, Rgba, f32)> =
        vec![(title.to_owned(), fonts.heading, white, 30.)];
    for paragraph in body {
        lines.push((String::new(), fonts.ui, dim, 8.));
        for line in wrap(p.text_renderer(), paragraph, fonts.ui, width) {
            lines.push((line, fonts.ui, dim, 21.));
        }
    }
    if veil == Veil::Locked {
        lines.push((String::new(), fonts.ui, dim, 16.));
        // One mark for each character that went to the phone.
        let marks = "● ".repeat(typed.min(24));
        lines.push((marks.trim_end().to_owned(), fonts.heading, white, 30.));
    }
    let height: f32 = lines.iter().map(|l| l.3).sum();
    let mut y = area.y + ((area.h - height) / 2.).max(8.);
    let x = area.x + (area.w - width) / 2.;
    for (text, font, color, line) in lines {
        p.text(
            Rect::new(x, y, width, line),
            &text,
            font,
            color,
            Align::Center,
        );
        y += line;
    }
}

/// One of the pictures on the buttons below the phone: 24 by 24, drawn
/// for this window so that it looks the same with every icon theme.
fn drawing(inner: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#E8E8EE" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{inner}</svg>"##
    )
}

const SPEAKER: &str = r##"<path d="M3.5 9.5h3l4.5-4v13l-4.5-4h-3z" fill="#E8E8EE"/>"##;
const PHONE: &str = r##"<rect x="7" y="2.5" width="10" height="19" rx="2"/>"##;

/// The buttons below the picture: name of the drawing, the drawing, what
/// the button says when the pointer rests on it, and what it sends. The
/// first three are the signs Android itself uses for them.
fn tools() -> [(&'static str, String, &'static str, Command); 7] {
    [
        (
            "starsync-back",
            drawing(r##"<path d="M15.5 5.5 6.5 12l9 6.5z" fill="#E8E8EE"/>"##),
            mark("Zurück"),
            Command::Back,
        ),
        (
            "starsync-home",
            drawing(r##"<circle cx="12" cy="12" r="6" fill="#E8E8EE"/>"##),
            mark("Start"),
            Command::Home,
        ),
        (
            "starsync-apps",
            drawing(r##"<rect x="6.5" y="6.5" width="11" height="11" rx="1.5" fill="#E8E8EE"/>"##),
            mark("Zuletzt benutzte Apps"),
            Command::Recents,
        ),
        (
            "starsync-quieter",
            drawing(&format!(
                r##"{SPEAKER}<path d="M15 9.5a3.5 3.5 0 0 1 0 5"/>"##
            )),
            mark("Leiser"),
            Command::VolumeDown,
        ),
        (
            "starsync-louder",
            drawing(&format!(
                r##"{SPEAKER}<path d="M15 9.5a3.5 3.5 0 0 1 0 5"/><path d="M17.8 6.8a7.4 7.4 0 0 1 0 10.4"/>"##
            )),
            mark("Lauter"),
            Command::VolumeUp,
        ),
        (
            "starsync-panel-off",
            drawing(&format!(r##"{PHONE}<path d="M4 20 20 4"/>"##)),
            mark("Display des Telefons aus, das Bild hier bleibt"),
            Command::PanelOff,
        ),
        (
            "starsync-panel-on",
            drawing(&format!(
                r##"{PHONE}<rect x="9.5" y="5.5" width="5" height="11" fill="#E8E8EE" stroke="none"/>"##
            )),
            mark("Display des Telefons an"),
            Command::PanelOn,
        ),
    ]
}

enum Msg {
    Mirror(Event),
    Failed(String),
    Started(Control),
}

struct Mirror {
    window: Window,
    shared: Rc<RefCell<Shared>>,
    plane: Option<VideoPlane>,
    view: WidgetId,
    status: WidgetId,
    /// What the status line says while nothing special is going on.
    name: String,
    /// Size of the newest picture.
    frame: (u32, u32),
}

impl Mirror {
    fn say(&self, rt: &mut Runtime, text: &str) {
        if let Some(app) = rt.ui(self.window) {
            app.with_widget::<Label, _>(self.status, |l, cx| l.set_text(cx, text));
        }
    }

    /// The picture or the state of the phone changed: shows the picture or
    /// the explanation, and says in the status line what a black picture
    /// without an explanation most likely is.
    fn judge(&mut self, rt: &mut Runtime, dark: bool, phone: Option<Phone>) {
        let (before, after, unexplained) = {
            let mut s = self.shared.borrow_mut();
            let before = s.veil();
            if phone.is_some() && phone != s.phone {
                s.typed = 0;
                s.phone = phone;
            }
            s.dark = dark;
            (
                before,
                s.veil(),
                dark && s.veil().is_none() && s.phone.is_some(),
            )
        };
        if before != after {
            let rect = self.shared.borrow().rect;
            if let Some(plane) = &mut self.plane {
                // The plane lies over the window. While the explanation is
                // painted there it shrinks to a black dot in the corner,
                // a picture of its own size so that nothing is scaled.
                match after {
                    Some(_) => {
                        plane.place(Rect::new(rect.x, rect.y, 2., 2.), 2, 2);
                        plane.present(rt, (2, 2), 8, &[0; 16]);
                    }
                    None => plane.place(rect, self.frame.0.max(1), self.frame.1.max(1)),
                }
            }
            if let Some(app) = rt.ui(self.window) {
                let view = self.view;
                app.with_widget::<PhoneView, _>(view, |_, cx| cx.request_paint());
            }
        }
        let text = if unexplained {
            tr("Schwarzes Bild: Manche Seiten (Passwörter, Banking) gibt Android an keine Kopie des Bildschirms. Tippen und Klicken kommen trotzdem an.").to_owned()
        } else {
            self.name.clone()
        };
        if !self.name.is_empty() {
            self.say(rt, &text);
        }
    }

    fn picture(&mut self, rt: &mut Runtime, p: Picture) {
        self.frame = (p.width, p.height);
        let dark = is_dark(&p);
        if dark != self.shared.borrow().dark {
            self.judge(rt, dark, None);
        }
        if self.shared.borrow().veil().is_some() {
            return;
        }
        let rect = self.shared.borrow().rect;
        if let Some(plane) = &mut self.plane {
            plane.place(rect, p.width, p.height);
            if plane
                .present(rt, (p.width, p.height), p.width as usize * 4, &p.data)
                .is_some()
            {
                return;
            }
        }
        // No plane: the picture is painted like any other. It comes as
        // blue, green, red; the painter wants red first.
        let mut data = p.data;
        for px in data.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        let still = IntSize::from_wh(p.width, p.height).and_then(|s| Pixmap::from_vec(data, s));
        self.shared.borrow_mut().still = still.map(Arc::new);
        if let Some(app) = rt.ui(self.window) {
            let view = self.view;
            app.with_widget::<PhoneView, _>(view, |_, cx| cx.request_paint());
        }
    }
}

fn build(app: &mut App, shared: &Rc<RefCell<Shared>>) -> (WidgetId, WidgetId, Vec<WidgetId>) {
    let gap = app.theme().metrics.spacing;
    let root = app.add(Flex::column().cross(CrossAlign::Stretch));
    let view = app.add_child(root, PhoneView(shared.clone()));
    app.update_props(view, |p| p.flex = 1.);
    let foot = app.add_child(
        root,
        Flex::column()
            .spacing(gap / 2.)
            .padding(Insets::all(gap))
            .cross(CrossAlign::Stretch),
    );
    let status = app.add_child(foot, Label::new(tr("Verbindet …")).style(LabelStyle::Dim));
    // One row, in the middle: the window is as narrow as a phone.
    let bar = app.add_child(
        foot,
        Flex::row()
            .spacing(gap / 2.)
            .main(MainAlign::Center)
            .cross(CrossAlign::Center),
    );
    let buttons = tools()
        .iter()
        .map(|(name, svg, tip, _)| {
            app.resources().icons.register(name, svg);
            let button = app.add_child(bar, Button::new("").icon(name));
            app.update_props(button, |p| {
                p.tooltip = Some(tr(tip).to_owned());
                // Seven real buttons side by side, as wide as the row
                // allows.
                p.flex = 1.;
                p.max = Size::new(64., f32::INFINITY);
            });
            button
        })
        .collect();
    app.set_root(root);
    (view, status, buttons)
}

/// Opens the window for the phone `serial` and starts mirroring it.
pub fn open(rt: &mut Runtime, serial: &str, name: &str, apk: PathBuf) -> Result<(), Error> {
    let shared = Rc::new(RefCell::new(Shared::default()));
    let mut built = None;
    // A phone is tall; the window must still fit the screen it opens on.
    let room = rt
        .outputs()
        .iter()
        .map(|o| o.size.h)
        .fold(f32::INFINITY, f32::min);
    let height = if room.is_finite() {
        (room - 120.).clamp(360., 880.)
    } else {
        880.
    };
    let mut desc = WindowDesc::toplevel(name, APP_ID, Size::new((height * 0.46).round(), height));
    desc.min_size = Some(Size::new(240., 360.));
    let window = rt.open_window(desc, |app| built = Some(build(app, &shared)))?;
    let (view, status, buttons) = built.ok_or(Error::Missing("widget tree"))?;
    let mirror = Rc::new(RefCell::new(Mirror {
        window,
        shared: shared.clone(),
        plane: rt.video_plane(window),
        view,
        status,
        name: String::new(),
        frame: (0, 0),
    }));
    if let Some(app) = rt.ui(window) {
        app.with_widget::<PhoneView, _>(view, |_, cx| cx.request_focus());
    }
    let handler = mirror.clone();
    let tx = rt.channel(move |rt, msg: Msg| {
        let mut m = handler.borrow_mut();
        match msg {
            Msg::Started(control) => m.shared.borrow_mut().control = Some(control),
            Msg::Failed(why) => {
                let text = format!(
                    "{} {}",
                    tr("Die Übertragung kam nicht zustande:"),
                    why.lines().next().unwrap_or_default()
                );
                m.say(rt, &text);
            }
            Msg::Mirror(Event::Info(i)) => {
                m.shared.borrow_mut().size = (i.width, i.height);
                let text = format!("{} · {} × {}", i.name, i.device_width, i.device_height);
                m.name = text.clone();
                m.say(rt, &text);
                if let Some(plane) = &mut m.plane {
                    plane.inhibit_idle(rt, true);
                }
            }
            Msg::Mirror(Event::Picture(p)) => m.picture(rt, p),
            Msg::Mirror(Event::State { locked, awake }) => {
                let dark = m.shared.borrow().dark;
                m.judge(rt, dark, Some(Phone { locked, awake }));
            }
            Msg::Mirror(Event::Clipboard(text)) => {
                if let Some(app) = rt.ui(m.window) {
                    let view = m.view;
                    app.with_widget::<PhoneView, _>(view, |_, cx| cx.set_clipboard(text));
                }
            }
            Msg::Mirror(Event::Ended(why)) => {
                m.shared.borrow_mut().control = None;
                let mut text = tr("Die Übertragung ist beendet.").to_owned();
                if let Some(line) = why.lines().find(|l| l.contains("starsync-mirror:")) {
                    text = format!("{text} {line}");
                }
                m.say(rt, &text);
            }
        }
    })?;
    let serial = serial.to_owned();
    std::thread::spawn(
        move || match starsync_mirror::start(&serial, &apk, &Options::default()) {
            Ok(session) => {
                tx.send(Msg::Started(session.control.clone()));
                while let Ok(e) = session.events.recv() {
                    let last = matches!(e, Event::Ended(_));
                    if !tx.send(Msg::Mirror(e)) || last {
                        break;
                    }
                }
            }
            Err(e) => {
                tx.send(Msg::Failed(e.to_string()));
            }
        },
    );
    let for_buttons = shared.clone();
    let commands = tools().map(|tool| tool.3);
    rt.on_action(window, move |_, a: Action| {
        if a.kind == ActionKind::Clicked {
            if let Some(i) = buttons.iter().position(|b| *b == a.source) {
                for_buttons.borrow().send(wire::command(commands[i]));
            }
        }
    });
    rt.on_close(window, move |rt| {
        // Ends the connection, and with it the program on the phone.
        if let Some(c) = shared.borrow_mut().control.take() {
            c.close();
        }
        mirror.borrow_mut().plane = None;
        rt.close_window(window);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, fill: u8) -> Picture {
        Picture {
            width,
            height,
            data: vec![fill; (width * height * 4) as usize],
        }
    }

    #[test]
    fn a_black_picture_is_told_from_a_dark_one() {
        assert!(is_dark(&picture(720, 1600, 0)));
        // What an encoder leaves of black.
        assert!(is_dark(&picture(720, 1600, 16)));
        assert!(!is_dark(&picture(720, 1600, 40)));
        // One lit line (a status bar) is a picture.
        let mut p = picture(720, 1600, 0);
        for px in p.data[..720 * 4 * 80].iter_mut() {
            *px = 200;
        }
        assert!(!is_dark(&p));
        // Too little data for its size is not looked at.
        p.data.truncate(100);
        assert!(!is_dark(&p));
    }

    #[test]
    fn only_a_black_picture_the_phone_explains_is_veiled() {
        let phone = |locked, awake| Some(Phone { locked, awake });
        // A picture is shown whatever the phone says.
        assert_eq!(veil(false, phone(true, true)), None);
        assert_eq!(veil(false, phone(false, false)), None);
        // Black before the phone has said anything: nothing is claimed.
        assert_eq!(veil(true, None), None);
        assert_eq!(veil(true, phone(true, true)), Some(Veil::Locked));
        assert_eq!(veil(true, phone(true, false)), Some(Veil::Asleep));
        assert_eq!(veil(true, phone(false, false)), Some(Veil::Asleep));
        // Unlocked and on: an app that protects its page, or simply black.
        assert_eq!(veil(true, phone(false, true)), None);
    }
}
