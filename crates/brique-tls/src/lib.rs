//! Encrypted connections (TLS 1.2 and 1.3) for the network functions of BRIQUE,
//! with [rustls](https://docs.rs/rustls). Certificates are always checked; there
//! is no way to turn this off.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, OnceLock};

use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, Error, RootCertStore, ServerConfig,
    ServerConnection, StreamOwned,
};

/// An encrypted connection to a server that proved its name.
pub struct Connection(StreamOwned<ClientConnection, TcpStream>);

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Who may vouch for a server: the authorities this computer trusts, and those
/// of Mozilla, because some systems only show a part of theirs.
fn authorities() -> RootCertStore {
    let mut store = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // one that cannot be read only means fewer servers to trust
    store.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    store
}

/// The ciphers, from `ring`. Deprecated only because they do not resist a future
/// quantum computer; what does needs a much larger library, harder to build.
#[allow(deprecated)]
fn ciphers() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Reading the authorities takes a while: once for each program.
fn config() -> Result<Arc<ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let config = ClientConfig::builder_with_provider(ciphers())
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(authorities())
                .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

/// Encrypts `stream`, which must lead to the server `host`. The time limits of
/// the stream apply.
pub fn connect(host: &str, mut stream: TcpStream) -> Result<Connection, String> {
    let name = ServerName::try_from(host.to_string())
        .map_err(|_| format!("`{host}` is not the name of a server"))?;
    let mut tls = ClientConnection::new(config()?, name).map_err(|e| explain(&e))?;
    while tls.is_handshaking() {
        tls.complete_io(&mut stream).map_err(|e| {
            match e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
                Some(e) => explain(e),
                None if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    "the server ended the connection: it may not speak `https` on this port".into()
                }
                None => match e.kind() {
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                        "no answer in time".into()
                    }
                    _ => e.to_string(),
                },
            }
        })?;
    }
    Ok(Connection(StreamOwned::new(tls, stream)))
}

fn explain(e: &Error) -> String {
    use CertificateError as C;
    match e {
        Error::InvalidCertificate(c) => {
            let why = match c {
                C::Expired | C::ExpiredContext { .. } => {
                    "it has expired, or the date of this computer is wrong"
                }
                C::NotValidYet | C::NotValidYetContext { .. } => {
                    "it is not valid yet, or the date of this computer is wrong"
                }
                C::NotValidForName | C::NotValidForNameContext { .. } => {
                    "it belongs to another server"
                }
                C::UnknownIssuer => "nobody this computer trusts has signed it",
                C::Revoked => "it was revoked",
                _ => return format!("the certificate of the server is not correct: {c}"),
            };
            format!("the certificate of the server is refused: {why}")
        }
        Error::InvalidMessage(_) => "the server does not speak `https` on this port".into(),
        e => format!("the encrypted connection failed: {e}"),
    }
}

/// The certificate of a server and its key.
pub struct Identity(Arc<ServerConfig>);

/// An encrypted connection with a visitor. Dropping it says goodbye.
pub struct Visitor(StreamOwned<ServerConnection, TcpStream>);

impl Identity {
    /// From the PEM texts of the certificate, with those that sign it, and of
    /// its private key.
    pub fn new(certificate: &str, key: &str) -> Result<Identity, String> {
        let chain = CertificateDer::pem_slice_iter(certificate.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("the certificate cannot be read: {e}"))?;
        if chain.is_empty() {
            return Err("there is no certificate: a PEM text begins with `-----BEGIN`".into());
        }
        let key = PrivateKeyDer::from_pem_slice(key.as_bytes())
            .map_err(|e| format!("the private key cannot be read: {e}"))?;
        let config = ServerConfig::builder_with_provider(ciphers())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .map_err(|e| format!("the certificate and the key are refused: {e}"))?;
        Ok(Identity(Arc::new(config)))
    }

    /// Encrypts what a visitor sends and receives; the handshake happens at the
    /// first read or write.
    pub fn accept(&self, stream: TcpStream) -> Result<Visitor, String> {
        let tls = ServerConnection::new(self.0.clone()).map_err(|e| explain(&e))?;
        Ok(Visitor(StreamOwned::new(tls, stream)))
    }
}

impl Read for Visitor {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for Visitor {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl Drop for Visitor {
    fn drop(&mut self) {
        if !self.0.conn.is_handshaking() {
            self.0.conn.send_close_notify();
            let _ = self.0.flush();
        }
    }
}
