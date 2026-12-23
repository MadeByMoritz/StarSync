// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The encrypted connection to a phone: TLS 1.3 in which both sides show a
//! certificate. Every certificate passes the handshake, which still proves
//! that the other side holds its key; whether it is trusted is decided
//! afterwards, by its fingerprint.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    ClientConfig, ClientConnection, Connection, DigitallySignedStruct, DistinguishedName,
    ServerConfig, ServerConnection, SignatureScheme,
};

use crate::identity::{fingerprint, Identity};
use crate::proto::Frame;

#[derive(Debug)]
struct Anyone(Arc<CryptoProvider>);

impl ServerCertVerifier for Anyone {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// For the side that is waited on: asks for a certificate and lets every
/// one pass the handshake, like [`Anyone`] does for the other side.
#[derive(Debug)]
struct AnyClient(Arc<CryptoProvider>);

impl ClientCertVerifier for AnyClient {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls(e: rustls::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What carries the connection: a port of the debugging bridge (USB), or
/// a socket that was handed over ready, as Bluetooth sockets are.
pub enum Sock {
    Tcp(TcpStream),
    Handed(UnixStream),
}

impl From<TcpStream> for Sock {
    fn from(s: TcpStream) -> Self {
        Sock::Tcp(s)
    }
}

impl From<OwnedFd> for Sock {
    /// Any connected stream socket; it is only read, written and closed.
    fn from(fd: OwnedFd) -> Self {
        Sock::Handed(UnixStream::from(fd))
    }
}

impl Sock {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Sock::Tcp(s) => Sock::Tcp(s.try_clone()?),
            Sock::Handed(s) => Sock::Handed(s.try_clone()?),
        })
    }

    fn shutdown(&self) {
        let _ = match self {
            Sock::Tcp(s) => s.shutdown(Shutdown::Both),
            Sock::Handed(s) => s.shutdown(Shutdown::Both),
        };
    }

    pub fn set_read_timeout(&self, limit: Option<Duration>) -> io::Result<()> {
        match self {
            Sock::Tcp(s) => s.set_read_timeout(limit),
            Sock::Handed(s) => s.set_read_timeout(limit),
        }
    }
}

impl Read for Sock {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Sock::Tcp(s) => s.read(buf),
            Sock::Handed(s) => s.read(buf),
        }
    }
}

impl Write for Sock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Sock::Tcp(s) => s.write(buf),
            Sock::Handed(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The sending half; any thread may use it.
pub struct Link {
    conn: Mutex<Connection>,
    /// Held while bytes are made and written, so records keep their order.
    out: Mutex<Sock>,
    /// Fingerprint of the certificate the phone showed.
    pub peer: String,
}

/// The receiving half; it belongs to one thread.
pub struct Incoming {
    link: Arc<Link>,
    sock: Sock,
    buffer: Vec<u8>,
}

/// Does the handshake over `sock` and hands out both halves.
///
/// The handshake has a time limit: a peer that accepts the connection and
/// then says nothing must not hold a thread forever.
pub fn connect(identity: &Identity, sock: impl Into<Sock>) -> io::Result<(Arc<Link>, Incoming)> {
    let mut sock = sock.into();
    sock.set_read_timeout(Some(Duration::from_secs(8)))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(tls)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anyone(provider)))
        .with_client_auth_cert(
            vec![CertificateDer::from(identity.certificate.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key.clone())),
        )
        .map_err(tls)?;
    let name = ServerName::try_from("starsync.invalid").map_err(io::Error::other)?;
    let mut conn = ClientConnection::new(Arc::new(config), name).map_err(tls)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock)?;
    }
    halves(conn.into(), sock)
}

/// The side that is waited on, as the app on the phone is: does the
/// handshake over `sock` and hands out both halves. On the computer this
/// stands in for a phone in tests.
pub fn accept(identity: &Identity, sock: impl Into<Sock>) -> io::Result<(Arc<Link>, Incoming)> {
    let mut sock = sock.into();
    sock.set_read_timeout(Some(Duration::from_secs(8)))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(tls)?
        .with_client_cert_verifier(Arc::new(AnyClient(provider)))
        .with_single_cert(
            vec![CertificateDer::from(identity.certificate.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key.clone())),
        )
        .map_err(tls)?;
    let mut conn = ServerConnection::new(Arc::new(config)).map_err(tls)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock)?;
    }
    halves(conn.into(), sock)
}

fn halves(conn: Connection, sock: Sock) -> io::Result<(Arc<Link>, Incoming)> {
    let peer = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| fingerprint(c.as_ref()))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the other side showed no certificate",
            )
        })?;
    sock.set_read_timeout(None)?;
    let link = Arc::new(Link {
        conn: Mutex::new(conn),
        out: Mutex::new(sock.try_clone()?),
        peer,
    });
    Ok((
        link.clone(),
        Incoming {
            link,
            sock,
            buffer: Vec::new(),
        },
    ))
}

impl Link {
    /// Writes what TLS has ready. The lock on the socket is taken first and
    /// kept while writing; the one on TLS only while the bytes are made.
    fn flush(&self, out: &mut Sock) -> io::Result<()> {
        let mut bytes = Vec::new();
        {
            let mut conn = lock(&self.conn);
            while conn.wants_write() {
                conn.write_tls(&mut bytes)?;
            }
        }
        out.write_all(&bytes)
    }

    pub fn send(&self, frame: &Frame) -> io::Result<()> {
        let bytes = frame.encode()?;
        let mut out = lock(&self.out);
        lock(&self.conn).writer().write_all(&bytes)?;
        self.flush(&mut out)
    }

    /// Ends the connection; the receiving thread sees its end.
    pub fn close(&self) {
        let mut out = lock(&self.out);
        lock(&self.conn).send_close_notify();
        let _ = self.flush(&mut out);
        out.shutdown();
    }
}

impl Incoming {
    /// The next frame; an error when the connection is over.
    pub fn frame(&mut self) -> io::Result<Frame> {
        let mut raw = [0u8; 16 * 1024];
        loop {
            if let Some(frame) = Frame::take(&mut self.buffer)? {
                return Ok(frame);
            }
            let n = self.sock.read(&mut raw)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let answer;
            {
                let mut conn = lock(&self.link.conn);
                let mut rest = &raw[..n];
                let mut plain = [0u8; 16 * 1024];
                while !rest.is_empty() {
                    conn.read_tls(&mut rest)?;
                    conn.process_new_packets().map_err(tls)?;
                    // Taken out after every step: TLS holds only so much
                    // decrypted data and refuses more while it is full.
                    loop {
                        match conn.reader().read(&mut plain) {
                            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                            Ok(k) => self.buffer.extend_from_slice(&plain[..k]),
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(e) => return Err(e),
                        }
                    }
                }
                answer = conn.wants_write();
            }
            if answer {
                let mut out = lock(&self.link.out);
                self.link.flush(&mut out)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Message;
    use std::net::TcpListener;
    use std::thread;

    fn identity(name: &str) -> Identity {
        let dir = std::env::temp_dir().join(format!("starsync-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let id = Identity::load_or_create(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        id
    }

    /// A phone made of the same parts: answers every clipboard text in
    /// capitals and sends one large file piece of its own accord.
    fn phone(listener: TcpListener, me: Identity) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let (link, mut incoming) = accept(&me, sock).unwrap();
            link.send(&Frame::Chunk {
                transfer: 9,
                data: vec![7; 60_000],
            })
            .unwrap();
            let mut seen = 0;
            while let Ok(frame) = incoming.frame() {
                if let Frame::Message(Message::Clipboard { text }) = frame {
                    seen += 1;
                    link.send(&Frame::Message(Message::Clipboard {
                        text: text.to_uppercase(),
                    }))
                    .unwrap();
                }
            }
            assert_eq!(seen, 40);
            link.peer.clone()
        })
    }

    #[test]
    fn both_sides_know_each_other_and_frames_cross_from_several_threads() {
        let (computer, telephone) = (identity("computer"), identity("phone"));
        let expected_phone = telephone.fingerprint();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let phone = phone(listener, telephone);
        let (link, mut incoming) =
            connect(&computer, TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
        assert_eq!(
            link.peer, expected_phone,
            "the computer sees the certificate of the phone"
        );
        // Four threads send at once while this one receives.
        let senders: Vec<_> = (0..4)
            .map(|t| {
                let link = link.clone();
                thread::spawn(move || {
                    for i in 0..10 {
                        link.send(&Frame::Message(Message::Clipboard {
                            text: format!("t{t}-{i}-{}", "x".repeat(3000)),
                        }))
                        .unwrap();
                    }
                })
            })
            .collect();
        let mut answers = 0;
        let mut chunk = false;
        while answers < 40 {
            match incoming.frame().unwrap() {
                Frame::Message(Message::Clipboard { text }) => {
                    assert!(text.starts_with('T') && text.ends_with("XXX"));
                    answers += 1;
                }
                Frame::Chunk { transfer: 9, data } => {
                    assert_eq!(data, vec![7; 60_000]);
                    chunk = true;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(chunk);
        for s in senders {
            s.join().unwrap();
        }
        link.close();
        assert!(incoming.frame().is_err(), "closed is closed");
        assert_eq!(
            phone.join().unwrap(),
            computer.fingerprint(),
            "the phone sees the certificate of the computer"
        );
    }
}
