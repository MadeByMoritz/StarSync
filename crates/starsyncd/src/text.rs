// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The few sentences the service and the command line say, in German and
//! English. The language is the one of the session.

use std::sync::OnceLock;

fn german() -> bool {
    static GERMAN: OnceLock<bool> = OnceLock::new();
    *GERMAN.get_or_init(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
            .is_some_and(|l| l.starts_with("de"))
    })
}

/// `de` in a German session, else `en`.
pub fn t<'a>(de: &'a str, en: &'a str) -> &'a str {
    if german() {
        de
    } else {
        en
    }
}
