// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The clipboard of the desktop, through `ext_data_control_v1`: what is
//! copied here goes to the phones, what a phone sends is put here.
//!
//! One thread reads what the compositor says. Requests may come from any
//! thread, so text from a phone is put on the clipboard right where it
//! arrives.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;

use starsync_core::proto::CLIPBOARD_LIMIT;
use wayland_client::backend::ObjectId;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self as device, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self as offer, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self as source, ExtDataControlSourceV1},
};

/// The forms text is offered in, the best first.
const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
/// Password managers mark what must not be passed on with this.
const SECRET: &str = "x-kde-passwordManagerHint";

struct Hands {
    conn: Connection,
    manager: ExtDataControlManagerV1,
    device: ExtDataControlDeviceV1,
    qh: QueueHandle<Watch>,
}

static HANDS: OnceLock<Mutex<Option<Hands>>> = OnceLock::new();

struct Watch {
    conn: Connection,
    /// The forms of each offer that was announced.
    offers: HashMap<ObjectId, Vec<String>>,
    copied: Sender<String>,
}

/// Puts text from a phone on the clipboard. Without a compositor that
/// offers the protocol nothing happens.
pub fn set(text: &str) {
    let hands = HANDS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(h) = hands.as_ref() {
        let src = h.manager.create_data_source(&h.qh, text.to_owned());
        for form in TEXT {
            src.offer(form.to_owned());
        }
        h.device.set_selection(Some(&src));
        let _ = h.conn.flush();
    }
}

/// Follows the clipboard; every text copied on the desktop goes to
/// `copied`. Returns false when the session offers no way to do that.
pub fn start(copied: Sender<String>) -> bool {
    let Ok(conn) = Connection::connect_to_env() else {
        return false;
    };
    let Ok((globals, mut queue)) = registry_queue_init::<Watch>(&conn) else {
        return false;
    };
    let qh = queue.handle();
    let (Ok(manager), Ok(seat)) = (
        globals.bind::<ExtDataControlManagerV1, _, _>(&qh, 1..=1, ()),
        globals.bind::<WlSeat, _, _>(&qh, 1..=1, ()),
    ) else {
        return false;
    };
    let device = manager.get_data_device(&seat, &qh, ());
    *HANDS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(Hands {
        conn: conn.clone(),
        manager,
        device,
        qh,
    });
    let mut watch = Watch {
        conn,
        offers: HashMap::new(),
        copied,
    };
    thread::spawn(move || {
        while queue.blocking_dispatch(&mut watch).is_ok() {}
        *HANDS
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    });
    true
}

impl Watch {
    fn selected(&mut self, chosen: Option<ExtDataControlOfferV1>) {
        let Some(chosen) = chosen else {
            return;
        };
        let forms = self.offers.remove(&chosen.id()).unwrap_or_default();
        let form = TEXT.iter().find(|t| forms.iter().any(|f| f == *t));
        if let (Some(form), false) = (form, forms.iter().any(|f| f == SECRET)) {
            if let Ok((mut from, to)) = std::io::pipe() {
                chosen.receive((*form).to_owned(), to.as_fd());
                drop(to);
                let _ = self.conn.flush();
                let copied = self.copied.clone();
                // The other program may take its time; reading waits on a
                // thread of its own.
                thread::spawn(move || {
                    let mut bytes = Vec::new();
                    let read = from
                        .by_ref()
                        .take(CLIPBOARD_LIMIT as u64 + 1)
                        .read_to_end(&mut bytes);
                    if read.is_ok() && !bytes.is_empty() && bytes.len() <= CLIPBOARD_LIMIT {
                        if let Ok(text) = String::from_utf8(bytes) {
                            let _ = copied.send(text);
                        }
                    }
                });
            }
        }
        chosen.destroy();
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Watch {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Watch: ignore WlSeat);
delegate_noop!(Watch: ignore ExtDataControlManagerV1);

impl Dispatch<ExtDataControlDeviceV1, ()> for Watch {
    fn event(
        me: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            device::Event::DataOffer { id } => {
                me.offers.insert(id.id(), Vec::new());
            }
            device::Event::Selection { id } => me.selected(id),
            device::Event::PrimarySelection { id: Some(id) } => {
                // What is merely marked is not what was copied.
                me.offers.remove(&id.id());
                id.destroy();
            }
            _ => {}
        }
    }

    event_created_child!(Watch, ExtDataControlDeviceV1, [
        device::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for Watch {
    fn event(
        me: &mut Self,
        proxy: &ExtDataControlOfferV1,
        event: offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let offer::Event::Offer { mime_type } = event {
            if let Some(forms) = me.offers.get_mut(&proxy.id()) {
                if forms.len() < 64 {
                    forms.push(mime_type);
                }
            }
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, String> for Watch {
    fn event(
        _: &mut Self,
        proxy: &ExtDataControlSourceV1,
        event: source::Event,
        text: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            source::Event::Send { fd, .. } => {
                let text = text.clone();
                // The reader may be slow; writing must not hold up the rest.
                thread::spawn(move || {
                    let _ = std::fs::File::from(fd).write_all(text.as_bytes());
                });
            }
            source::Event::Cancelled => proxy.destroy(),
            _ => {}
        }
    }
}
