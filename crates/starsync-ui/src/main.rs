// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! `starsync`: the window of StarSync.

mod mirror;
mod ui;

use std::process::ExitCode;

use orbit_i18n::tr;

const CATALOG_EN: &str = include_str!("../i18n/en.toml");

const SYNOPSES: [&str; 3] = ["", "--mirror [PHONE]", "--send [PHONE] [FILE]..."];

fn main() -> ExitCode {
    orbit_cli::standard!("", "--mirror [PHONE]", "--send [PHONE] [FILE]...");
    orbit_i18n::add_catalog(CATALOG_EN);
    let base = orbit_xdg::BaseDirs::from_process();
    orbit_settings::language::apply(&orbit_settings::Store::from_base(&base));
    // An argument that is not UTF-8 is a file name; it stays what it is.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let Some(start) = ui::Start::parse(&args) else {
        eprintln!("{}", orbit_cli::usage("starsync", &SYNOPSES));
        return ExitCode::from(2);
    };
    // Files named on the command line go on their way without a window.
    let start = match ui::send_now(start) {
        Ok(start) => start,
        Err(true) => return ExitCode::SUCCESS,
        Err(false) => {
            // Who sent from the file manager sees no terminal: the window
            // shows which phone is there and what it lacks.
            eprintln!("{}", tr("Kein gekoppeltes Telefon ist verbunden."));
            ui::Start::Window
        }
    };
    if orbit_kit::wayland::run(|rt| {
        orbit_look::follow(rt, |t| t)?;
        ui::install(rt, start)
    })
    .is_err()
    {
        eprintln!("{}", tr("StarSync konnte nicht gestartet werden"));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
