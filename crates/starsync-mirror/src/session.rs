// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! One mirror, from copying the app to the phone to the last packet.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use starsync_core::adb;

use crate::decode::{Decoder, Picture};
use crate::wire;

/// Where the app lies on the phone while it mirrors.
const ON_PHONE: &str = "/data/local/tmp/starsync.apk";
const MAIN: &str = "de.madebymoritz.starsync.mirror.Main";

#[derive(Debug, Clone)]
pub struct Options {
    /// The longer side of the picture is at most this.
    pub max_side: u32,
    pub bit_rate: u32,
    pub frame_rate: u32,
    pub audio: bool,
    /// The panel of the phone is dark while it is mirrored.
    pub panel_off: bool,
    /// The sound goes here as raw PCM instead of to the loudspeakers.
    pub audio_file: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_side: 1600,
            bit_rate: 8_000_000,
            frame_rate: 60,
            audio: true,
            panel_off: false,
            audio_file: None,
        }
    }
}

/// What the phone says about its picture.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub device_width: u32,
    #[serde(default)]
    pub device_height: u32,
    #[serde(default)]
    pub rotation: u32,
    #[serde(default)]
    pub name: String,
}

pub enum Event {
    /// The shape of the picture; again after every turn of the phone.
    Info(Info),
    Picture(Picture),
    /// Text was copied on the phone.
    Clipboard(String),
    /// The phone was locked or unlocked, its screen went on or off.
    State {
        locked: bool,
        awake: bool,
    },
    /// Over; the text says why, in words of the programs involved.
    Ended(String),
}

/// Sends input to the phone; any thread may hold a copy.
#[derive(Clone)]
pub struct Control(Arc<Mutex<TcpStream>>);

impl Control {
    pub fn send(&self, packet: &[u8]) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write_all(packet)
            .is_ok()
    }

    /// Ends the mirror: the phone stops its part when the line closes.
    pub fn close(&self) {
        let _ = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shutdown(Shutdown::Both);
    }
}

pub struct Session {
    pub events: Receiver<Event>,
    pub control: Control,
    server: Child,
    serial: String,
    port: u16,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.close();
        adb::unforward(&self.serial, self.port);
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn word() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Starts the mirror of the phone `serial` with the app in `apk`.
pub fn start(serial: &str, apk: &Path, options: &Options) -> io::Result<Session> {
    adb::push(serial, apk, ON_PHONE)?;
    // A name of its own, so two mirrors do not meet, and a word only this
    // program knows: the port on this computer is open to everyone on it.
    let secret = word()?;
    let name = format!("starsync-mirror-{}", &secret[..8]);
    let secret = word()?;
    let command = format!(
        "CLASSPATH={ON_PHONE} app_process / {MAIN} {name} max={} bitrate={} fps={} audio={} off={} 2>&1",
        options.max_side,
        options.bit_rate,
        options.frame_rate,
        u8::from(options.audio),
        u8::from(options.panel_off),
    );
    let mut server = adb::spawn(serial, &command)?;
    let mut said = String::new();
    let said_later: Arc<Mutex<Vec<String>>> = Arc::default();
    let ready = (|| {
        // The input stays open (it lives in `server`): closing it would
        // end the shell on some phones.
        let stdin = server.stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        stdin.write_all(format!("{secret}\n").as_bytes())?;
        stdin.flush()?;
        let mut out = BufReader::new(server.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?);
        out.read_line(&mut said)?;
        if said.trim() != "ready" {
            let mut rest = String::new();
            let _ = out.read_to_string(&mut rest);
            return Err(io::Error::other(format!("{said}{rest}").trim().to_owned()));
        }
        // What the phone prints from here on tells why something does not
        // work. The last lines are kept; reading also keeps the pipe from
        // filling up and blocking the mirror.
        let said = said_later.clone();
        thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                let mut kept = said.lock().unwrap_or_else(PoisonError::into_inner);
                if kept.len() >= 12 {
                    kept.remove(0);
                }
                kept.push(line);
            }
        });
        Ok(())
    })();
    if let Err(e) = ready {
        let _ = server.kill();
        let _ = server.wait();
        return Err(e);
    }
    let port = match adb::forward(serial, &name) {
        Ok(p) => p,
        Err(e) => {
            let _ = server.kill();
            return Err(e);
        }
    };
    let connect = || -> io::Result<TcpStream> {
        let mut s = TcpStream::connect(("127.0.0.1", port))?;
        s.set_nodelay(true)?;
        s.write_all(secret.as_bytes())?;
        Ok(s)
    };
    let stream = match connect() {
        Ok(s) => s,
        Err(e) => {
            adb::unforward(serial, port);
            let _ = server.kill();
            return Err(e);
        }
    };
    let control = Control(Arc::new(Mutex::new(stream.try_clone()?)));
    let (tx, events) = mpsc::channel();
    let options = options.clone();
    thread::spawn(move || {
        let mut why = receive(stream, &tx, &options)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        // The phone may still be writing down why it stopped.
        thread::sleep(Duration::from_millis(200));
        for line in said_later
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            why.push('\n');
            why.push_str(line);
        }
        let _ = tx.send(Event::Ended(why));
    });
    Ok(Session {
        events,
        control,
        server,
        serial: serial.to_owned(),
        port,
    })
}

/// Where the sound goes.
enum Sound {
    File(File),
    Player(Child),
    None,
}

impl Sound {
    fn open(options: &Options) -> Self {
        if !options.audio {
            return Sound::None;
        }
        if let Some(path) = &options.audio_file {
            return File::create(path).map(Sound::File).unwrap_or(Sound::None);
        }
        // Raw mode: without it pw-play takes its input for a sound file
        // and gives up on a bare stream.
        Command::new("pw-play")
            .args([
                "--raw",
                "--rate",
                "48000",
                "--channels",
                "2",
                "--format",
                "s16",
                "--latency",
                "40ms",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Sound::Player)
            .unwrap_or(Sound::None)
    }

    fn play(&mut self, pcm: &[u8]) {
        let failed = match self {
            Sound::File(f) => f.write_all(pcm).is_err(),
            Sound::Player(p) => p.stdin.as_mut().is_none_or(|i| i.write_all(pcm).is_err()),
            Sound::None => false,
        };
        if failed {
            *self = Sound::None;
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        if let Sound::Player(p) = self {
            p.stdin = None;
            let _ = p.kill();
            let _ = p.wait();
        }
    }
}

fn receive(mut stream: TcpStream, tx: &Sender<Event>, options: &Options) -> io::Result<()> {
    let mut decoder: Option<Decoder> = None;
    let mut sound = Sound::open(options);
    // The phone says nothing for a while only when something is wrong.
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    loop {
        let (kind, data) = wire::read(&mut stream)?;
        match kind {
            wire::INFO => {
                let info: Info = serde_json::from_slice(&data)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                if info.width == 0 || info.height == 0 || info.width > 8192 || info.height > 8192 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "picture size"));
                }
                // Another shape is another stream: a decoder of its own.
                decoder = Some(Decoder::start(
                    info.width,
                    info.height,
                    tx.clone(),
                    Event::Picture,
                )?);
                if tx.send(Event::Info(info)).is_err() {
                    return Ok(());
                }
            }
            wire::VIDEO if data.len() > 9 => {
                if let Some(d) = &mut decoder {
                    d.feed(&data[9..])?;
                }
            }
            wire::AUDIO if data.len() > 8 => sound.play(&data[8..]),
            wire::CLIPBOARD => {
                let text = String::from_utf8_lossy(&data).into_owned();
                tx.send(Event::Clipboard(text))
                    .map_err(|_| io::ErrorKind::BrokenPipe)?;
            }
            wire::STATE if !data.is_empty() => {
                tx.send(Event::State {
                    locked: data[0] & wire::STATE_LOCKED != 0,
                    awake: data[0] & wire::STATE_AWAKE != 0,
                })
                .map_err(|_| io::ErrorKind::BrokenPipe)?;
            }
            _ => {}
        }
    }
}
