// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! `starsyncctl`: the service of StarSync from the command line.

mod text;

use std::path::PathBuf;
use std::process::ExitCode;

use starsync_core::ipc::{ask, watch, Device, Request, State, Status};
use text::t;

fn usage() -> &'static str {
    t(
        "Aufruf: starsyncctl BEFEHL [TELEFON] [...]\n\n\
         \x20 status                    Telefone und ihr Zustand\n\
         \x20 watch                     wie status, bei jeder Änderung neu\n\
         \x20 json                      der Zustand als JSON\n\
         \x20 pair TELEFON              koppeln oder der Anfrage zustimmen\n\
         \x20 unpair TELEFON            Kopplung beenden\n\
         \x20 forget FINGERABDRUCK      ein nicht verbundenes Telefon vergessen\n\
         \x20 ring TELEFON [off]        Telefon klingeln lassen oder das beenden\n\
         \x20 send TELEFON DATEI ...    Dateien an das Telefon senden\n\
         \x20 url TELEFON ADRESSE       einen Link an das Telefon senden\n\
         \x20 clip TELEFON TEXT         Text in die Zwischenablage des Telefons\n\
         \x20 install TELEFON           die App auf das Telefon bringen\n\
         \x20 set NAME on|off           notifications, clipboard, files, media\n\n\
         TELEFON ist die Seriennummer aus status; mit nur einem Telefon genügt „-“.",
        "Usage: starsyncctl COMMAND [PHONE] [...]\n\n\
         \x20 status                    phones and their state\n\
         \x20 watch                     like status, again after every change\n\
         \x20 json                      the state as JSON\n\
         \x20 pair PHONE                pair, or agree to the request\n\
         \x20 unpair PHONE              end the pairing\n\
         \x20 forget FINGERPRINT        forget a phone that is not connected\n\
         \x20 ring PHONE [off]          make the phone ring, or end that\n\
         \x20 send PHONE FILE ...       send files to the phone\n\
         \x20 url PHONE ADDRESS         send a link to the phone\n\
         \x20 clip PHONE TEXT           text for the clipboard of the phone\n\
         \x20 install PHONE             put the app on the phone\n\
         \x20 set NAME on|off           notifications, clipboard, files, media\n\n\
         PHONE is the serial number from status; with one phone only, \"-\" will do.",
    )
}

fn status(s: Status) -> &'static str {
    match s {
        Status::Unauthorized => t(
            "am Telefon USB-Debugging für diesen Rechner zulassen",
            "allow USB debugging for this computer on the phone",
        ),
        Status::Offline => t("nicht verbunden", "not connected"),
        Status::NoApp => t(
            "App fehlt (starsyncctl install)",
            "app missing (starsyncctl install)",
        ),
        Status::Starting => t("verbindet", "connecting"),
        Status::Unpaired => t("nicht gekoppelt", "not paired"),
        Status::Paired => t("gekoppelt", "paired"),
    }
}

fn show(state: &State) {
    if !state.adb {
        println!(
            "{}",
            t(
                "Die Debugging-Brücke (adb) ist nicht installiert.",
                "The debugging bridge (adb) is not installed."
            )
        );
    }
    if state.devices.is_empty() {
        println!(
            "{}",
            t("Kein Telefon angeschlossen.", "No phone connected.")
        );
    }
    for d in &state.devices {
        let name = if d.name.is_empty() { &d.model } else { &d.name };
        println!("{}  {}  {}", d.serial, name, status(d.status));
        if d.status == Status::Unpaired && !d.code.is_empty() {
            let who = match (d.wanted, d.offered) {
                (true, _) => t("wartet auf das Telefon", "waiting for the phone"),
                (false, true) => t("das Telefon möchte koppeln", "the phone wants to pair"),
                _ => "",
            };
            println!(
                "    {} {} {}  {who}",
                t("Code", "code"),
                &d.code[..3],
                &d.code[3..]
            );
        }
        if let Some(level) = d.battery {
            println!(
                "    {} {level} %{}",
                t("Akku", "battery"),
                if d.charging {
                    t(", lädt", ", charging")
                } else {
                    ""
                }
            );
        }
        for n in &d.notifications {
            println!(
                "    [{}] {}: {}",
                n.app,
                n.title,
                n.text.lines().next().unwrap_or_default()
            );
        }
        for tr in &d.transfers {
            let arrow = if tr.outgoing { "→" } else { "←" };
            let end = match tr.good {
                None => format!("{} / {}", tr.done, tr.size),
                Some(true) => t("angekommen", "arrived").to_owned(),
                Some(false) => t("fehlgeschlagen", "failed").to_owned(),
            };
            println!("    {arrow} {}  {end}", tr.name);
        }
    }
    for k in &state.known {
        if !state.devices.iter().any(|d| d.fingerprint == k.fingerprint) {
            println!(
                "{}  {}  {}",
                &k.fingerprint[..16.min(k.fingerprint.len())],
                k.name,
                t("gekoppelt, nicht angeschlossen", "paired, not connected")
            );
        }
    }
}

/// The serial number meant by `word`: itself, or the only phone for "-".
fn phone(word: &str) -> Result<String, String> {
    if word != "-" {
        return Ok(word.to_owned());
    }
    let state = ask(&Request::State)
        .map_err(|e| e.to_string())?
        .state
        .unwrap_or_default();
    let usable: Vec<&Device> = state.devices.iter().collect();
    match usable.as_slice() {
        [one] => Ok(one.serial.clone()),
        _ => Err(t(
            "„-“ geht nur mit genau einem Telefon.",
            "\"-\" needs exactly one phone.",
        )
        .to_owned()),
    }
}

fn request(args: &[String]) -> Result<Request, String> {
    let need = |i: usize| args.get(i).cloned().ok_or_else(|| usage().to_owned());
    Ok(match args[0].as_str() {
        "pair" => Request::Pair {
            serial: phone(&need(1)?)?,
        },
        "unpair" => Request::Unpair {
            serial: phone(&need(1)?)?,
        },
        "forget" => Request::Forget {
            fingerprint: need(1)?,
        },
        "ring" => Request::Ring {
            serial: phone(&need(1)?)?,
            on: args.get(2).map(String::as_str) != Some("off"),
        },
        "send" => {
            let serial = phone(&need(1)?)?;
            need(2)?;
            let paths = args[2..]
                .iter()
                .map(|p| std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p)))
                .collect();
            Request::Send { serial, paths }
        }
        "url" => Request::Url {
            serial: phone(&need(1)?)?,
            url: need(2)?,
        },
        "clip" => Request::Clipboard {
            serial: phone(&need(1)?)?,
            text: args[2..].join(" "),
        },
        "install" => Request::Install {
            serial: phone(&need(1)?)?,
        },
        "set" => Request::Set {
            name: need(1)?,
            on: need(2)? == "on",
        },
        _ => return Err(usage().to_owned()),
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let down = |e: std::io::Error| {
        eprintln!(
            "starsyncctl: {} ({e})",
            t(
                "der Dienst starsyncd antwortet nicht",
                "the service starsyncd does not answer"
            )
        );
        ExitCode::from(2)
    };
    match args.first().map(String::as_str) {
        None | Some("-h" | "--help" | "help") => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("starsyncctl {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("status") => match ask(&Request::State) {
            Ok(r) => {
                show(&r.state.unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(e) => down(e),
        },
        Some("json") => match ask(&Request::State) {
            Ok(r) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&r.state.unwrap_or_default()).unwrap_or_default()
                );
                ExitCode::SUCCESS
            }
            Err(e) => down(e),
        },
        Some("watch") => match watch(|state| {
            show(&state);
            println!();
            true
        }) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => down(e),
        },
        Some(_) => {
            match request(&args) {
                Err(text) => {
                    eprintln!("{text}");
                    ExitCode::from(2)
                }
                Ok(r) => {
                    match ask(&r) {
                        Ok(reply) if reply.ok => ExitCode::SUCCESS,
                        Ok(_) => {
                            eprintln!("starsyncctl: {}", t("das ging nicht (Telefon nicht verbunden oder nicht gekoppelt?)", "that did not work (phone not connected or not paired?)"));
                            ExitCode::FAILURE
                        }
                        Err(e) => down(e),
                    }
                }
            }
        }
    }
}
