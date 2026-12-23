// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Connects to the app through a forwarded port and prints what it says.
//!   cargo run -p starsync-core --example handshake -- PORT STATE-DIR

use std::net::TcpStream;

use starsync_core::identity::{code, Identity};
use starsync_core::link::connect;
use starsync_core::proto::{Frame, Message, VERSION};

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|p| p.parse().ok()).expect("port");
    let dir = args.next().expect("directory");
    let identity = Identity::load_or_create(std::path::Path::new(&dir))?;
    let (link, mut incoming) = connect(&identity, TcpStream::connect(("127.0.0.1", port))?)?;
    println!(
        "phone {} code {}",
        link.peer,
        code(&identity.fingerprint(), &link.peer)
    );
    link.send(&Frame::Message(Message::Hello {
        v: VERSION,
        id: identity.id.clone(),
        name: identity.name.clone(),
        kind: "desktop".into(),
    }))?;
    println!("{:?}", incoming.frame()?);
    link.send(&Frame::Message(Message::Ping))?;
    println!("{:?}", incoming.frame()?);
    link.close();
    Ok(())
}
