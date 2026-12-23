// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Mirrors a phone without a window and does what the steps say; for
//! trying the mirror out and for tests.
//!
//!   record SERIAL APK OUTDIR [option ...] STEP ...
//!
//! Options: max=N panel-off no-audio. Steps: wait:SECONDS, shot:NAME (the
//! newest picture as OUTDIR/NAME.ppm), tap:X,Y and swipe:X1,Y1,X2,Y2 (in
//! points of the picture), text:WORDS, key:NUMBER, home, back, recents,
//! wake, notifications, hide, off, on, clip:TEXT, paste:TEXT.

use std::io::Write;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use starsync_mirror::decode::Picture;
use starsync_mirror::wire::{self, Command, Touch};
use starsync_mirror::{start, Event, Options};

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (serial, apk, out) = (&args[0], Path::new(&args[1]), Path::new(&args[2]));
    std::fs::create_dir_all(out)?;
    let mut options = Options {
        audio_file: Some(out.join("audio.raw")),
        ..Options::default()
    };
    let mut steps = Vec::new();
    for a in &args[3..] {
        match a.as_str() {
            "panel-off" => options.panel_off = true,
            "no-audio" => options.audio = false,
            _ if a.starts_with("max=") => options.max_side = a[4..].parse().unwrap_or(1600),
            _ => steps.push(a.clone()),
        }
    }
    let session = start(serial, apk, &options)?;
    let mut last: Option<Picture> = None;
    let (mut w, mut h) = (0u16, 0u16);
    let mut pictures = 0u32;
    // Lets `time` pass while everything the phone sends is taken in.
    let mut pump = |time: Duration, last: &mut Option<Picture>, w: &mut u16, h: &mut u16| -> bool {
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match session.events.recv_timeout(left) {
                Ok(Event::Info(i)) => {
                    println!(
                        "info {}x{} of {}x{} rotation {}",
                        i.width, i.height, i.device_width, i.device_height, i.rotation
                    );
                    (*w, *h) = (i.width as u16, i.height as u16);
                }
                Ok(Event::Picture(p)) => {
                    pictures += 1;
                    *last = Some(p);
                }
                Ok(Event::Clipboard(t)) => println!("clipboard {t:?}"),
                Ok(Event::State { locked, awake }) => {
                    println!("state locked={locked} awake={awake}")
                }
                Ok(Event::Ended(why)) => {
                    println!("ended {why:?}");
                    return false;
                }
                Err(_) => return true,
            }
        }
    };
    if !pump(Duration::from_secs(3), &mut last, &mut w, &mut h) {
        return Ok(());
    }
    let send = |p: Vec<u8>| {
        session.control.send(&p);
    };
    let pair = |s: &str| -> Vec<u16> { s.split(',').filter_map(|v| v.parse().ok()).collect() };
    for step in steps {
        let (name, value) = step.split_once(':').unwrap_or((&step, ""));
        match name {
            "wait" => {
                if !pump(
                    Duration::from_secs_f32(value.parse().unwrap_or(1.0)),
                    &mut last,
                    &mut w,
                    &mut h,
                ) {
                    break;
                }
            }
            "shot" => {
                if let Some(p) = &last {
                    let mut f = std::io::BufWriter::new(std::fs::File::create(
                        out.join(format!("{value}.ppm")),
                    )?);
                    write!(f, "P6\n{} {}\n255\n", p.width, p.height)?;
                    for px in p.data.as_chunks::<4>().0 {
                        f.write_all(&[px[2], px[1], px[0]])?;
                    }
                    println!("shot {value} {}x{}", p.width, p.height);
                } else {
                    println!("shot {value}: no picture yet");
                }
            }
            "tap" => {
                let v = pair(value);
                send(wire::touch(Touch::Down, 0, v[0], v[1], w, h));
                sleep(Duration::from_millis(60));
                send(wire::touch(Touch::Up, 0, v[0], v[1], w, h));
            }
            "swipe" => {
                let v = pair(value);
                send(wire::touch(Touch::Down, 0, v[0], v[1], w, h));
                for i in 1..=12i32 {
                    let x = i32::from(v[0]) + (i32::from(v[2]) - i32::from(v[0])) * i / 12;
                    let y = i32::from(v[1]) + (i32::from(v[3]) - i32::from(v[1])) * i / 12;
                    sleep(Duration::from_millis(16));
                    send(wire::touch(Touch::Move, 0, x as u16, y as u16, w, h));
                }
                send(wire::touch(Touch::Up, 0, v[2], v[3], w, h));
            }
            "text" => send(wire::text(value)),
            "key" => {
                let code = value.parse().unwrap_or(0);
                send(wire::key(true, code, 0, 0));
                send(wire::key(false, code, 0, 0));
            }
            "home" => send(wire::command(Command::Home)),
            "back" => send(wire::command(Command::Back)),
            "recents" => send(wire::command(Command::Recents)),
            "wake" => send(wire::command(Command::Wake)),
            "notifications" => send(wire::command(Command::ShowNotifications)),
            "hide" => send(wire::command(Command::HidePanels)),
            "off" => send(wire::command(Command::PanelOff)),
            "on" => send(wire::command(Command::PanelOn)),
            "clip" => send(wire::set_clipboard(value, false)),
            "paste" => send(wire::set_clipboard(value, true)),
            _ => println!("unknown step {step}"),
        }
    }
    drop(session.control.clone());
    println!("pictures {pictures}");
    if std::env::var_os("RECORD_SAID").is_some() {
        // Ends the mirror and prints what the phone wrote meanwhile.
        session.control.send(&[0xff, 0xff, 0xff, 0xff, 0xff]);
        while let Ok(e) = session.events.recv_timeout(Duration::from_secs(3)) {
            if let Event::Ended(why) = e {
                println!("phone said: {why}");
                break;
            }
        }
    }
    Ok(())
}
