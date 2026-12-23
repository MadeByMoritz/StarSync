// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Notifications of the phone on the desktop, through whatever service
//! shows notifications there (`org.freedesktop.Notifications`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use zbus::export::futures_core::Stream;
use zbus::{Connection, MatchRule, MessageStream, Variant};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

pub struct Notes {
    conn: Connection,
    /// Number of the notification on the desktop for (device, key).
    shown: Mutex<HashMap<(String, String), u32>>,
}

/// The body is shown with markup by most services.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Notes {
    /// `None` when the session has no bus; then nothing is shown.
    pub fn connect() -> Option<Arc<Self>> {
        let conn = zbus::block_on(Connection::session()).ok()?;
        Some(Arc::new(Self {
            conn,
            shown: Mutex::default(),
        }))
    }

    fn notify(&self, app: &str, old: u32, icon: &str, title: &str, body: &str) -> Option<u32> {
        let hints: HashMap<&str, Variant<'_>> =
            HashMap::from([("desktop-entry", Variant::from("pinkstaros-starsync"))]);
        let args = (
            app,
            old,
            icon,
            title,
            plain(body),
            Vec::<&str>::new(),
            hints,
            -1i32,
        );
        zbus::block_on(async {
            let reply = self
                .conn
                .call_method(Some(NAME), PATH, Some(NAME), "Notify", &args)
                .await
                .ok()?;
            reply.body().deserialize::<u32>().ok()
        })
    }

    /// Shows a notification of a phone, or replaces the one with its key.
    pub fn show(
        &self,
        device: &str,
        key: &str,
        app: &str,
        title: &str,
        text: &str,
        icon: Option<&Path>,
    ) {
        let at = (device.to_owned(), key.to_owned());
        let old = self.lock().get(&at).copied().unwrap_or(0);
        let icon = icon.and_then(Path::to_str).unwrap_or("phone");
        if let Some(id) = self.notify(app, old, icon, title, text) {
            self.lock().insert(at, id);
        }
    }

    /// A message of StarSync itself.
    pub fn say(&self, title: &str, body: &str) {
        self.notify("StarSync", 0, "phone", title, body);
    }

    /// Takes back a notification the phone has removed.
    pub fn close(&self, device: &str, key: &str) {
        let id = self.lock().remove(&(device.to_owned(), key.to_owned()));
        if let Some(id) = id {
            let _ = zbus::block_on(self.conn.call_method(
                Some(NAME),
                PATH,
                Some(NAME),
                "CloseNotification",
                &id,
            ));
        }
    }

    /// Takes back everything of a phone that is gone.
    pub fn close_all(&self, device: &str) {
        let keys: Vec<String> = self
            .lock()
            .keys()
            .filter(|(d, _)| d == device)
            .map(|(_, k)| k.clone())
            .collect();
        for key in keys {
            self.close(device, &key);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), u32>> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs until the bus is gone and calls `dismissed` with device and key
    /// whenever the user puts one of the notifications away.
    pub fn follow(&self, dismissed: impl Fn(&str, &str)) {
        let Ok(rule) = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(NAME)
            .member("NotificationClosed")
            .build()
        else {
            return;
        };
        let Ok(mut stream) = zbus::block_on(MessageStream::for_match_rule(rule, &self.conn, None))
        else {
            return;
        };
        loop {
            let next = zbus::block_on(std::future::poll_fn(|cx| {
                std::pin::Pin::new(&mut stream).poll_next(cx)
            }));
            let Some(Ok(message)) = next else {
                return;
            };
            let Ok((id, reason)) = message.body().deserialize::<(u32, u32)>() else {
                continue;
            };
            let at = {
                let mut shown = self.lock();
                let at = shown
                    .iter()
                    .find(|(_, v)| **v == id)
                    .map(|(k, _)| k.clone());
                if let Some(k) = &at {
                    shown.remove(k);
                }
                at
            };
            // 2: put away by the user. Timeouts and our own closing are not
            // a wish to remove it on the phone.
            if let (Some((device, key)), 2) = (at, reason) {
                dismissed(&device, &key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn markup_is_shown_as_text() {
        assert_eq!(
            super::plain("a < b & <b>c</b>"),
            "a &lt; b &amp; &lt;b&gt;c&lt;/b&gt;"
        );
    }
}
