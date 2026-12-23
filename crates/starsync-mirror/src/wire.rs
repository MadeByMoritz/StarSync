// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The packets of the mirror: one byte of kind, four bytes of length (big
//! endian), then the payload. `docs/MIRROR.md` describes every kind.

use std::io::{self, Read};

/// Kinds from the phone.
pub const INFO: u8 = 1;
pub const VIDEO: u8 = 2;
pub const AUDIO: u8 = 3;
pub const CLIPBOARD: u8 = 4;
/// One byte: bit 0 the phone is locked, bit 1 its screen is on.
pub const STATE: u8 = 5;
pub const STATE_LOCKED: u8 = 1;
pub const STATE_AWAKE: u8 = 2;
/// Kinds to the phone.
pub const TOUCH: u8 = 1;
pub const KEY: u8 = 2;
pub const TEXT: u8 = 3;
pub const SCROLL: u8 = 4;
pub const COMMAND: u8 = 5;
pub const SET_CLIPBOARD: u8 = 6;
pub const KEYFRAME: u8 = 7;

/// Nothing larger is read from the phone.
pub const LIMIT: usize = 16 << 20;

pub fn read(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    from.read_exact(&mut head)?;
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if length > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "packet too large",
        ));
    }
    let mut data = vec![0u8; length];
    from.read_exact(&mut data)?;
    Ok((head[0], data))
}

pub fn packet(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(kind);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// What a finger or the mouse does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Down = 0,
    Up = 1,
    Move = 2,
    Cancel = 3,
}

/// Things the phone does on one word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Back = 1,
    Home = 2,
    Recents = 3,
    Power = 4,
    VolumeUp = 5,
    VolumeDown = 6,
    Wake = 7,
    Menu = 8,
    /// The panel of the phone goes dark; the picture keeps coming.
    PanelOff = 9,
    PanelOn = 10,
    ShowNotifications = 11,
    HidePanels = 12,
}

/// A touch at `x`, `y` of a picture `w` wide and `h` high.
pub fn touch(action: Touch, pointer: u8, x: u16, y: u16, w: u16, h: u16) -> Vec<u8> {
    let mut p = vec![action as u8, pointer];
    for v in [x, y, w, h] {
        p.extend_from_slice(&v.to_be_bytes());
    }
    packet(TOUCH, &p)
}

/// A key of Android by its number, with the modifiers Android knows.
pub fn key(press: bool, code: u32, meta: u32, repeat: u8) -> Vec<u8> {
    let mut p = vec![u8::from(!press)];
    p.extend_from_slice(&code.to_be_bytes());
    p.extend_from_slice(&meta.to_be_bytes());
    p.push(repeat);
    packet(KEY, &p)
}

pub fn text(s: &str) -> Vec<u8> {
    packet(TEXT, s.as_bytes())
}

/// The wheel at `x`, `y`: `dx` and `dy` in 120ths of a notch.
pub fn scroll(x: u16, y: u16, w: u16, h: u16, dx: i16, dy: i16) -> Vec<u8> {
    let mut p = Vec::with_capacity(12);
    for v in [x, y, w, h] {
        p.extend_from_slice(&v.to_be_bytes());
    }
    p.extend_from_slice(&dx.to_be_bytes());
    p.extend_from_slice(&dy.to_be_bytes());
    packet(SCROLL, &p)
}

pub fn command(c: Command) -> Vec<u8> {
    packet(COMMAND, &[c as u8])
}

/// Text for the clipboard of the phone; with `paste` it is typed in too.
pub fn set_clipboard(s: &str, paste: bool) -> Vec<u8> {
    let mut p = vec![u8::from(paste)];
    p.extend_from_slice(s.as_bytes());
    packet(SET_CLIPBOARD, &p)
}

pub fn keyframe() -> Vec<u8> {
    packet(KEYFRAME, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_have_their_layout() {
        assert_eq!(command(Command::Home), [COMMAND, 0, 0, 0, 1, 2]);
        assert_eq!(
            touch(Touch::Down, 0, 0x0102, 0x0304, 720, 1600),
            [TOUCH, 0, 0, 0, 10, 0, 0, 1, 2, 3, 4, 0x02, 0xd0, 0x06, 0x40]
        );
        assert_eq!(
            key(true, 66, 0x1000, 0),
            [KEY, 0, 0, 0, 10, 0, 0, 0, 0, 66, 0, 0, 0x10, 0, 0]
        );
        assert_eq!(key(false, 4, 0, 0)[5], 1);
        assert_eq!(text("hé"), [TEXT, 0, 0, 0, 3, b'h', 0xc3, 0xa9]);
        assert_eq!(
            scroll(1, 2, 3, 4, -120, 120)[13..],
            [0xff, 0x88, 0x00, 0x78]
        );
        assert_eq!(
            set_clipboard("a", true),
            [SET_CLIPBOARD, 0, 0, 0, 2, 1, b'a']
        );
        let mut line = &packet(VIDEO, &[9, 8, 7])[..];
        assert_eq!(read(&mut line).unwrap(), (VIDEO, vec![9, 8, 7]));
        let mut huge = &[VIDEO, 0xff, 0xff, 0xff, 0xff][..];
        assert!(read(&mut huge).is_err());
    }
}
