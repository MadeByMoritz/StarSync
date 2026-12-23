// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! A media player that plays nothing: it shows up on the session bus like
//! one (MPRIS), names a title and writes down what it is asked to do. For
//! trying out the media control of StarSync without a real player.
//!
//!   cargo run -p starsyncd --example mpris_stub

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use zbus::{interface, OwnedVariant, Variant};

struct Player {
    playing: AtomicBool,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    #[zbus(property)]
    fn playback_status(&self) -> String {
        if self.playing.load(Ordering::Relaxed) {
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
        let now = !self.playing.load(Ordering::Relaxed);
        self.playing.store(now, Ordering::Relaxed);
        println!("PlayPause -> {}", if now { "Playing" } else { "Paused" });
    }

    fn next(&self) {
        println!("Next");
    }

    fn previous(&self) {
        println!("Previous");
    }
}

fn main() -> zbus::Result<()> {
    let _conn = zbus::block_on(async {
        zbus::connection::Builder::session()
            .serve_at(
                "/org/mpris/MediaPlayer2",
                Player {
                    playing: AtomicBool::new(true),
                },
            )
            .name("org.mpris.MediaPlayer2.stub")
            .build()
            .await
    })?;
    println!("stub player is on the bus");
    loop {
        std::thread::park();
    }
}
