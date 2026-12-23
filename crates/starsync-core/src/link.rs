// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! The encrypted connection to a phone: TLS 1.3 in which both sides show a
//! certificate. Every certificate passes the handshake, which still proves
//! that the other side holds its key; whether it is trusted is decided
//! afterwards, by its fingerprint.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};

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
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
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

/// The sending half; any thread may use it.
pub struct Link {
    conn: Mutex<ClientConnection>,
    /// Held while bytes are made and written, so records keep their order.
    out: Mutex<TcpStream>,
    /// Fingerprint of the certificate the phone showed.
    pub peer: String,
}

/// The receiving half; it belongs to one thread.
pub struct Incoming {
    link: Arc<Link>,
    sock: TcpStream,
    buffer: Vec<u8>,
}

/// Does the handshake over `sock` and hands out both halves.
pub fn connect(identity: &Identity, mut sock: TcpStream) -> io::Result<(Arc<Link>, Incoming)> {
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
    let peer = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| fingerprint(c.as_ref()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the phone showed no certificate"))?;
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
    fn flush(&self, out: &mut TcpStream) -> io::Result<()> {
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
        let _ = out.shutdown(Shutdown::Both);
    }
}

impl Incoming {
    /// The next frame; an error when the connection is over.
    pub fn next(&mut self) -> io::Result<Frame> {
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
                while !rest.is_empty() {
                    conn.read_tls(&mut rest)?;
                    conn.process_new_packets().map_err(tls)?;
                }
                let mut plain = [0u8; 16 * 1024];
                loop {
                    match conn.reader().read(&mut plain) {
                        Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                        Ok(k) => self.buffer.extend_from_slice(&plain[..k]),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(e) => return Err(e),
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
