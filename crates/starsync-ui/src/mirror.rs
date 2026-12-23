// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The window that shows the screen of the phone and passes on what mouse
//! and keyboard do in it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use orbit_i18n::tr;
use orbit_kit::{
    event::{KeyEvent, Keysym, MouseButton, ScrollDelta},
    geom::{Insets, Point, Rect, Size},
    layout::{CrossAlign, Flex, Wrap},
    painter::Painter,
    theme::Rgba,
    tiny_skia::{IntSize, Pixmap},
    wayland::{video::VideoPlane, Error, Runtime, Window, WindowDesc},
    widget::{PaintCx, Response, Widget, WidgetEvent},
    widgets::{Button, Label, LabelStyle},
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
}

impl Shared {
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
        if let (Some(still), Some((r, _))) = (&s.still, s.picture_rect()) {
            p.image(r, still, 1.0);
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
            WidgetEvent::Key(e) => self.key(&e),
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

/// The buttons below the picture and what each one sends.
const TOOLS: [(&str, Command); 7] = [
    ("Zurück", Command::Back),
    ("Start", Command::Home),
    ("Apps", Command::Recents),
    ("Leiser", Command::VolumeDown),
    ("Lauter", Command::VolumeUp),
    ("Display aus", Command::PanelOff),
    ("Display an", Command::PanelOn),
];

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
}

impl Mirror {
    fn say(&self, rt: &mut Runtime, text: &str) {
        if let Some(app) = rt.ui(self.window) {
            app.with_widget::<Label, _>(self.status, |l, cx| l.set_text(cx, text));
        }
    }

    fn picture(&mut self, rt: &mut Runtime, p: Picture) {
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
    let bar = app.add_child(foot, Wrap::new().spacing(gap / 2.));
    let buttons = TOOLS
        .iter()
        .map(|(label, _)| app.add_child(bar, Button::new(tr(label))))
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
                m.say(rt, &text);
                if let Some(plane) = &mut m.plane {
                    plane.inhibit_idle(rt, true);
                }
            }
            Msg::Mirror(Event::Picture(p)) => m.picture(rt, p),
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
    rt.on_action(window, move |_, a: Action| {
        if a.kind == ActionKind::Clicked {
            if let Some(i) = buttons.iter().position(|b| *b == a.source) {
                for_buttons.borrow().send(wire::command(TOOLS[i].1));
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
