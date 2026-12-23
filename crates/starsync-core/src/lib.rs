// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The desktop side of StarSync, without any window or service around it:
//! the messages, who is trusted, the encrypted connection to the phone and
//! the debugging bridge that carries it over USB.

pub mod adb;
pub mod files;
pub mod identity;
pub mod ipc;
pub mod link;
pub mod proto;
