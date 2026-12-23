// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! What plays on the computer, for the phones: every media player of the
//! session offers itself on the bus as `org.mpris.MediaPlayer2.*` (MPRIS).
//! The one that plays, or else the first, is told to the phones, and the
//! phones may pause it and skip.

use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use starsync_core::proto::Message;
use zbus::{Connection, OwnedVariant, Variant};

use crate::hub::{lock, Hub};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
/// How often the players are asked.
const LOOK: Duration = Duration::from_secs(2);

/// What the phones are told.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Now {
    /// Name of the player on the bus; empty when nothing plays.
    pub bus: String,
    pub player: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

impl Now {
    pub fn message(&self) -> Message {
        Message::Media {
            player: self.player.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            playing: self.playing,
        }
    }
}

fn clip(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// Title and artists out of the metadata of a player.
pub fn describe(metadata: &HashMap<String, OwnedVariant>) -> (String, String) {
    let title = match metadata.get("xesam:title").map(|v| &**v) {
        Some(Variant::Str(s)) => clip(s.as_str()),
        _ => String::new(),
    };
    let artist = metadata
        .get("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
        .map(|a| clip(&a.join(", ")))
        .unwrap_or_default();
    (title, artist)
}

async fn players(conn: &Connection) -> Vec<String> {
    let Ok(bus) = zbus::Proxy::new(
        conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    else {
        return Vec::new();
    };
    let names: Vec<String> = bus.call("ListNames", &()).await.unwrap_or_default();
    let mut found: Vec<String> = names
        .into_iter()
        .filter(|n| n.starts_with(PREFIX))
        .collect();
    found.sort();
    found
}

async fn ask(conn: &Connection, bus: &str) -> Option<Now> {
    let player = zbus::Proxy::new(conn, bus, PATH, PLAYER).await.ok()?;
    let status: String = player.get_property("PlaybackStatus").await.ok()?;
    let metadata: HashMap<String, OwnedVariant> =
        player.get_property("Metadata").await.unwrap_or_default();
    let (title, artist) = describe(&metadata);
    Some(Now {
        bus: bus.to_owned(),
        player: clip(
            bus.trim_start_matches(PREFIX)
                .split('.')
                .next()
                .unwrap_or_default(),
        ),
        title,
        artist,
        playing: status == "Playing",
    })
}

/// The player to tell about: one that plays, else the first with a title.
async fn current(conn: &Connection) -> Now {
    let mut first = None;
    for bus in players(conn).await {
        if let Some(now) = ask(conn, &bus).await {
            if now.playing {
                return now;
            }
            if first.is_none() && !now.title.is_empty() {
                first = Some(now);
            }
        }
    }
    first.unwrap_or_default()
}

/// Runs for as long as the service does; without a bus it returns at once.
pub fn run(hub: &Arc<Hub>) {
    let Ok(conn) = zbus::block_on(Connection::session()) else {
        return;
    };
    loop {
        let on = lock(&hub.settings).media;
        let now = if on {
            zbus::block_on(current(&conn))
        } else {
            Now::default()
        };
        let changed = {
            let mut told = lock(&hub.playing);
            let changed = *told != now;
            *told = now.clone();
            changed
        };
        if changed {
            let serials: Vec<String> = lock(&hub.devices).keys().cloned().collect();
            for serial in serials {
                hub.send(&serial, now.message());
            }
        }
        thread::sleep(LOOK);
    }
}

/// Does what a phone asked for with the player the phones were told about.
pub fn act(hub: &Hub, action: &str) {
    let method = match action {
        "play_pause" => "PlayPause",
        "next" => "Next",
        "previous" => "Previous",
        _ => return,
    };
    let bus = lock(&hub.playing).bus.clone();
    if bus.is_empty() || !lock(&hub.settings).media {
        return;
    }
    let _ = zbus::block_on(async {
        let conn = Connection::session().await?;
        conn.call_method(Some(bus.as_str()), PATH, Some(PLAYER), method, &())
            .await
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_artists_are_read() {
        let v = |v: Variant<'static>| OwnedVariant::try_from(v).unwrap();
        let metadata = HashMap::from([
            (
                "xesam:title".to_owned(),
                v(Variant::from("Ein Lied\nmit Umbruch".to_owned())),
            ),
            (
                "xesam:artist".to_owned(),
                v(Variant::from(vec!["Ada".to_owned(), "Grace".to_owned()])),
            ),
            ("mpris:length".to_owned(), v(Variant::from(5i64))),
        ]);
        assert_eq!(
            describe(&metadata),
            ("Ein Liedmit Umbruch".to_owned(), "Ada, Grace".to_owned())
        );
        assert_eq!(describe(&HashMap::new()), (String::new(), String::new()));
        let n = Now {
            bus: "org.mpris.MediaPlayer2.vlc".into(),
            player: "vlc".into(),
            title: "T".into(),
            artist: "A".into(),
            playing: true,
        };
        assert_eq!(
            n.message(),
            Message::Media {
                player: "vlc".into(),
                title: "T".into(),
                artist: "A".into(),
                playing: true
            }
        );
    }
}
