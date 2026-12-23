// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! `starsync`: the window of StarSync.

mod mirror;
mod ui;

use std::process::ExitCode;

use orbit_i18n::tr;

const CATALOG_EN: &str = include_str!("../i18n/en.toml");

fn main() -> ExitCode {
    orbit_cli::standard!("");
    orbit_i18n::add_catalog(CATALOG_EN);
    let base = orbit_xdg::BaseDirs::from_process();
    orbit_settings::language::apply(&orbit_settings::Store::from_base(&base));
    if orbit_kit::wayland::run(|rt| {
        orbit_look::follow(rt, |t| t)?;
        ui::install(rt)
    })
    .is_err()
    {
        eprintln!("{}", tr("StarSync konnte nicht gestartet werden"));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
