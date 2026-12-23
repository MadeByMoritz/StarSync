// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The screen of the phone on the computer.
//!
//! The app of StarSync is copied to the phone as a file and its mirror part
//! is started there through the debugging bridge, as the shell. It sends
//! the picture as H.264 and the sound as PCM over a local socket, and
//! takes touches, keys and text back. Nothing has to be installed or
//! confirmed on the phone beyond USB debugging.
//!
//! The picture is decoded by `ffmpeg`, a program of its own that the
//! system brings; the sound goes to `pw-play`.

pub mod decode;
pub mod session;
pub mod wire;

pub use session::{start, Control, Event, Options, Session};
