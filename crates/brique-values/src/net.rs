//! Built-in functions for TCP, UDP, HTTP and URLs.
//!
//! What comes from the network is never trusted: anything malformed or too
//! large is an `Err` the program can handle, not an error that stops it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{
    Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use brique_types::{IoFn, SocketKind};

use crate::database::Database;
use crate::library::{fault, mismatch, Fault, Stack};
use crate::process::Process;
use crate::worker::Link;
use crate::{upload, Key, RuntimeErrorKind, Value};

/// An encrypted connection.
pub trait Encrypted: Read + Write {}
impl<T: Read + Write> Encrypted for T {}

/// Encrypts a connection to the server of this name.
pub type Encrypt = fn(&str, TcpStream) -> Result<Box<dyn Encrypted>, String>;

/// Set from outside, so that an executable that never uses `https` does not
/// carry what it needs.
static ENCRYPT: OnceLock<Encrypt> = OnceLock::new();

/// An encrypted connection that a server keeps: tasks may share it.
pub type Secured = Box<dyn Encrypted + Send>;
/// Encrypts what a visitor sends and receives. Dropping the result says goodbye.
pub type Acceptor = Arc<dyn Fn(TcpStream) -> Result<Secured, String> + Send + Sync>;
/// Makes an [`Acceptor`] from a certificate and its key, both in PEM.
pub type Secure = fn(&str, &str) -> Result<Acceptor, String>;

static SECURE: OnceLock<Secure> = OnceLock::new();

/// Makes `https` work, for the whole process: addresses and `tls_listen`.
pub fn set_encryption(connect: Encrypt, listen: Secure) {
    let _ = ENCRYPT.set(connect);
    let _ = SECURE.set(listen);
}

/// How long to wait for the other side, unless the program says otherwise.
const TIMEOUT: Duration = Duration::from_secs(30);
/// Bytes in the first line and the headers of an HTTP message.
const MAX_HEAD: usize = 64 * 1024;
const MAX_REDIRECTS: usize = 10;
const END: &str = "end of connection";

/// An open socket. It closes when the program calls `close`, or when nothing
/// refers to it any more.
pub struct Socket {
    kind: SocketKind,
    open: RefCell<Option<Open>>,
}

/// Shared with the threads that wait for it (see [`crate::wait`]).
#[derive(Clone)]
pub(crate) enum Open {
    Listener(Arc<Listening>),
    Connection(Arc<Connection>),
    Udp(Arc<Messages>),
    Database(Arc<Mutex<Box<dyn Database>>>),
    Process(Arc<Process>),
    Worker(Arc<Link>),
}

pub(crate) struct Listening {
    listener: TcpListener,
    /// Closed by the program while a thread was waiting.
    closed: AtomicBool,
    waiting: AtomicUsize,
    /// For `tls_listen`.
    secure: Option<Acceptor>,
}

pub(crate) struct Messages {
    socket: UdpSocket,
    closed: AtomicBool,
    waiting: AtomicUsize,
}

/// A connection can be read and written at the same time, by two tasks.
pub(crate) struct Connection {
    stream: TcpStream,
    /// For a visitor of `tls_listen`: everything goes through it. `None` inside
    /// once the answer is finished.
    secure: Option<Mutex<Option<Secured>>>,
    /// Received, not given to the program yet.
    received: Mutex<Vec<u8>>,
    writing: Mutex<()>,
    /// The request read last was a `HEAD`: its answer has no body.
    head: AtomicBool,
}

/// The reading side of a connection, for one operation.
struct Reader<'a> {
    stream: Box<dyn Read + 'a>,
    buffer: MutexGuard<'a, Vec<u8>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A function that waits, without anything that belongs to the program's thread.
pub(crate) type Job = Box<dyn FnOnce() -> Result<Answer, String> + Send>;

/// What such a function gives.
pub(crate) enum Answer {
    Unit,
    Int(i64),
    Bool(bool),
    Text(String),
    Map(Headers),
    Tuple(Vec<Answer>),
    List(Vec<Answer>),
    Open(SocketKind, Open),
}

impl Answer {
    pub fn into_value(self) -> Value {
        match self {
            Answer::Unit => Value::Unit,
            Answer::Int(n) => Value::Int(n),
            Answer::Bool(b) => Value::Bool(b),
            Answer::Text(t) => string(t),
            Answer::Map(m) => map(m),
            Answer::Tuple(parts) => tuple(parts.into_iter().map(Answer::into_value).collect()),
            Answer::List(parts) => {
                Value::List(Rc::new(parts.into_iter().map(Answer::into_value).collect()))
            }
            Answer::Open(kind, open) => value(kind, open),
        }
    }
}

impl Open {
    /// Ends the operations that wait for it in other threads.
    fn wake(&self) {
        match self {
            // no task waits for one
            Open::Database(_) => {}
            Open::Worker(w) => w.close(),
            Open::Process(p) => {
                if Arc::strong_count(p) > 1 {
                    p.kill();
                }
            }
            Open::Connection(c) => {
                if Arc::strong_count(c) > 1 {
                    let _ = c.stream.shutdown(Shutdown::Both);
                }
            }
            Open::Listener(l) => {
                l.closed.store(true, Ordering::SeqCst);
                if let Ok(a) = l.listener.local_addr() {
                    for _ in 0..l.waiting.load(Ordering::SeqCst) {
                        let _ = TcpStream::connect_timeout(&nearby(a), Duration::from_secs(1));
                    }
                }
            }
            Open::Udp(u) => {
                u.closed.store(true, Ordering::SeqCst);
                if let Ok(a) = u.socket.local_addr() {
                    for _ in 0..u.waiting.load(Ordering::SeqCst) {
                        let _ = u.socket.send_to(&[], nearby(a));
                    }
                }
            }
        }
    }
}

/// How to reach `a` from this computer: `0.0.0.0` only means "everywhere".
fn nearby(mut a: SocketAddr) -> SocketAddr {
    if a.ip().is_unspecified() {
        a.set_ip(if a.is_ipv4() {
            Ipv4Addr::LOCALHOST.into()
        } else {
            Ipv6Addr::LOCALHOST.into()
        });
    }
    a
}

impl Listening {
    fn accept(&self) -> Result<Connection, String> {
        let closed = || Err("the listener is closed".to_string());
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let r = if self.closed.load(Ordering::SeqCst) {
            closed()
        } else {
            match self.listener.accept() {
                _ if self.closed.load(Ordering::SeqCst) => closed(),
                Ok((s, _)) => self.connection(s),
                Err(e) => Err(format!("cannot accept a connection: {e}")),
            }
        };
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        r
    }

    fn connection(&self, stream: TcpStream) -> Result<Connection, String> {
        let Some(secure) = &self.secure else {
            return Connection::new(stream);
        };
        let kept = stream.try_clone().map_err(|e| problem(&e))?;
        let mut connection = Connection::new(kept)?;
        // the handshake waits for the first read: a slow visitor delays nobody
        connection.secure = Some(Mutex::new(Some(secure(stream)?)));
        Ok(connection)
    }
}

/// Reads an encrypted connection, holding it only for one read.
struct Locked<'a>(&'a Mutex<Option<Secured>>);

impl Read for Locked<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match &mut *lock(self.0) {
            Some(secured) => secured.read(buffer),
            None => Ok(0),
        }
    }
}

impl Messages {
    fn receive(&self) -> Result<Answer, String> {
        let mut buffer = vec![0; 65536];
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let r = self.socket.recv_from(&mut buffer);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        if self.closed.load(Ordering::SeqCst) {
            return Err("the socket is closed".into());
        }
        let (n, from) = r.map_err(|e| format!("cannot receive: {}", problem(&e)))?;
        buffer.truncate(n);
        let text = String::from_utf8(buffer).map_err(|_| "what was received is not UTF-8 text")?;
        Ok(Answer::Tuple(vec![
            Answer::Text(text),
            Answer::Text(from.ip().to_string()),
            Answer::Int(i64::from(from.port())),
        ]))
    }
}

impl Socket {
    pub fn kind(&self) -> SocketKind {
        self.kind
    }

    pub(crate) fn open(&self) -> Option<Open> {
        self.open.borrow().clone()
    }
}

impl std::fmt::Debug for Socket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{}>", self.kind.name())
    }
}

pub(crate) fn value(kind: SocketKind, open: Open) -> Value {
    Value::Socket(Rc::new(Socket {
        kind,
        open: RefCell::new(Some(open)),
    }))
}

fn problem(e: &std::io::Error) -> String {
    match e.kind() {
        // the first is what Unix says, the second what Windows says
        ErrorKind::WouldBlock | ErrorKind::TimedOut => "no answer in time".to_string(),
        // without the message that ends an encrypted connection, somebody may
        // have cut it
        ErrorKind::UnexpectedEof => "the connection was cut before the end".to_string(),
        _ => e.to_string(),
    }
}

impl Connection {
    fn open(host: &str, port: u16) -> Result<Connection, String> {
        let failed = |why: String| format!("cannot connect to {host}:{port}: {why}");
        let addresses = (host, port)
            .to_socket_addrs()
            .map_err(|e| failed(e.to_string()))?;
        let mut why = "no address".to_string();
        for a in addresses {
            match TcpStream::connect_timeout(&a, TIMEOUT) {
                Ok(s) => return Connection::new(s).map_err(failed),
                Err(e) => why = problem(&e),
            }
        }
        Err(failed(why))
    }

    fn new(stream: TcpStream) -> Result<Connection, String> {
        let ready = stream
            .set_read_timeout(Some(TIMEOUT))
            .and_then(|()| stream.set_write_timeout(Some(TIMEOUT)))
            // small messages leave at once
            .and_then(|()| stream.set_nodelay(true));
        ready.map_err(|e| problem(&e))?;
        Ok(Connection {
            stream,
            secure: None,
            received: Mutex::new(Vec::new()),
            writing: Mutex::new(()),
            head: AtomicBool::new(false),
        })
    }

    fn reader(&self) -> Reader<'_> {
        let stream: Box<dyn Read + '_> = match &self.secure {
            Some(secure) => Box::new(Locked(secure)),
            None => Box::new(&self.stream),
        };
        Reader {
            stream,
            buffer: lock(&self.received),
        }
    }

    /// Nothing more will be written.
    fn finish(&self) {
        if let Some(secure) = &self.secure {
            // the goodbye of the encryption leaves first
            lock(secure).take();
        }
        let _ = self.stream.shutdown(Shutdown::Write);
    }

    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        let _one = lock(&self.writing);
        let failed = |e: std::io::Error| format!("cannot write: {}", problem(&e));
        let Some(secure) = &self.secure else {
            return (&self.stream).write_all(bytes).map_err(failed);
        };
        match &mut *lock(secure) {
            Some(secured) => secured
                .write_all(bytes)
                .and_then(|()| secured.flush())
                .map_err(failed),
            None => Err("the connection is closed".into()),
        }
    }
}

impl Reader<'_> {
    /// Receives more; `false` at the end.
    fn fill(&mut self) -> Result<bool, String> {
        let mut chunk = [0; 16 * 1024];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(n) => {
                    self.buffer.extend_from_slice(&chunk[..n]);
                    return Ok(n > 0);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("cannot read: {}", problem(&e))),
            }
        }
    }

    /// What was received, without cutting a character in two.
    fn text(&mut self, limit: usize) -> Result<String, String> {
        loop {
            let good = match std::str::from_utf8(&self.buffer) {
                Ok(t) => t.len(),
                Err(e) if e.valid_up_to() == 0 && e.error_len().is_some() => {
                    return Err("what was received is not UTF-8 text".into())
                }
                Err(e) => e.valid_up_to(),
            };
            if good > limit {
                return Err(format!("more than the limit of {limit} bytes was received"));
            }
            if good > 0 {
                let rest = self.buffer.split_off(good);
                let text = std::mem::replace(&mut *self.buffer, rest);
                return String::from_utf8(text).map_err(|e| e.to_string());
            }
            if !self.fill()? {
                return Err(if self.buffer.is_empty() {
                    END.into()
                } else {
                    "what was received is not UTF-8 text".into()
                });
            }
        }
    }

    /// A line without its end, which may be missing from the last one.
    fn line(&mut self, limit: usize) -> Result<Vec<u8>, String> {
        let mut seen = 0;
        loop {
            if let Some(n) = self.buffer[seen..].iter().position(|b| *b == b'\n') {
                let rest = self.buffer.split_off(seen + n + 1);
                let mut line = std::mem::replace(&mut *self.buffer, rest);
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return if line.len() > limit {
                    Err(format!("a line is longer than the limit of {limit} bytes"))
                } else {
                    Ok(line)
                };
            }
            seen = self.buffer.len();
            // the end of the line may have arrived in part
            if seen > limit + 1 {
                return Err(format!("a line is longer than the limit of {limit} bytes"));
            }
            if !self.fill()? {
                return if self.buffer.is_empty() {
                    Err(END.into())
                } else {
                    Ok(std::mem::take(&mut *self.buffer))
                };
            }
        }
    }

    /// Receives `n` bytes for nothing.
    fn forget(&mut self, n: usize) {
        let mut left = n;
        loop {
            left = left.saturating_sub(self.buffer.len());
            self.buffer.clear();
            if left == 0 || !self.fill().unwrap_or(false) {
                return;
            }
        }
    }

    /// Exactly `n` bytes.
    fn exactly(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.buffer.len() < n {
            if !self.fill()? {
                return Err("the connection ended before the message".into());
            }
        }
        let rest = self.buffer.split_off(n);
        Ok(std::mem::replace(&mut *self.buffer, rest))
    }

    /// The first line and the headers of an HTTP message, names in lower case.
    fn http_head(&mut self) -> Result<(String, Headers), String> {
        let mut room = MAX_HEAD;
        let mut next = |c: &mut Reader<'_>| -> Result<String, String> {
            let line = c.line(room)?;
            room = room.saturating_sub(line.len() + 2);
            Ok(String::from_utf8_lossy(&line).into_owned())
        };
        let first = next(self)?;
        let mut headers = Headers::new();
        loop {
            let line = next(self).map_err(|e| {
                if e == END {
                    "the connection ended before the message".to_string()
                } else {
                    e
                }
            })?;
            if line.is_empty() {
                return Ok((first, headers));
            }
            let (name, text) = line
                .split_once(':')
                .filter(|(n, _)| is_token(n))
                .ok_or("malformed HTTP header")?;
            let text = text.trim_matches([' ', '\t']);
            headers
                .entry(name.to_ascii_lowercase())
                .and_modify(|t| {
                    t.push_str(", ");
                    t.push_str(text);
                })
                .or_insert_with(|| text.to_string());
        }
    }

    /// The body announced by `headers`; `None` if they do not say where it ends.
    fn http_body(&mut self, headers: &Headers, limit: usize) -> Result<Option<Vec<u8>>, String> {
        let too_large = || too_large(limit);
        let length = headers.get("content-length");
        let Some(coding) = headers.get("transfer-encoding") else {
            let Some(n) = length else {
                return Ok(None);
            };
            let n = decimal(n).ok_or("malformed Content-Length")?;
            if n > limit {
                return Err(too_large());
            }
            return self.exactly(n).map(Some);
        };
        // both at once is how requests are smuggled past a proxy
        if length.is_some() || !coding.eq_ignore_ascii_case("chunked") {
            return Err("unsupported Transfer-Encoding".into());
        }
        let mut body = Vec::new();
        loop {
            let line = self.line(1024)?;
            let size = String::from_utf8_lossy(&line);
            let size = size.split(';').next().unwrap_or("").trim();
            let hex = !size.is_empty() && size.bytes().all(|b| b.is_ascii_hexdigit());
            let n = usize::from_str_radix(size, 16)
                .ok()
                .filter(|_| hex)
                .ok_or("malformed HTTP chunk")?;
            if n > limit - body.len() {
                return Err(too_large());
            }
            if n == 0 {
                // what may follow the last chunk is not used
                let mut room = MAX_HEAD;
                loop {
                    let l = self.line(room)?;
                    if l.is_empty() {
                        return Ok(Some(body));
                    }
                    room = room.saturating_sub(l.len() + 2);
                }
            }
            body.extend(self.exactly(n)?);
            if !self.line(0)?.is_empty() {
                return Err("malformed HTTP chunk".into());
            }
        }
    }
}

pub(crate) type Headers = BTreeMap<String, String>;

/// A number written with digits only.
fn decimal(text: &str) -> Option<usize> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    text.parse().ok().filter(|_| digits)
}

/// Can it be an HTTP method or the name of a header?
fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Writes the headers of the program, which cannot replace those that say where
/// the message ends, nor contain a line of their own.
fn write_headers(out: &mut String, headers: &Headers) -> Result<(), String> {
    for (name, text) in headers {
        if !is_token(name) || text.chars().any(|c| c.is_control() && c != '\t') {
            return Err(format!("{name:?} is not a correct HTTP header"));
        }
        let lower = name.to_ascii_lowercase();
        if ["content-length", "transfer-encoding", "connection"].contains(&&*lower) {
            return Err(format!("the header `{name}` is written by BRIQUE"));
        }
        out.push_str(&format!("{name}: {text}\r\n"));
    }
    Ok(())
}

fn has(headers: &Headers, name: &str) -> bool {
    headers.keys().any(|k| k.eq_ignore_ascii_case(name))
}

fn utf8(body: Vec<u8>) -> Result<String, String> {
    String::from_utf8(body).map_err(|_| "the HTTP body is not UTF-8 text".into())
}

#[derive(Debug, Clone, PartialEq)]
struct Url {
    scheme: String,
    host: String,
    /// 0 if the address has none and the scheme has no usual one.
    port: u16,
    path: String,
    query: String,
}

impl Url {
    fn parse(text: &str) -> Result<Url, String> {
        let bad = |why: &str| format!("{text:?} is not a correct URL: {why}");
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(bad("it contains a space"));
        }
        let (scheme, rest) = text
            .split_once("://")
            .filter(|(s, _)| {
                s.starts_with(|c: char| c.is_ascii_alphabetic())
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
            })
            .ok_or_else(|| bad("it must start as in `http://`"))?;
        let scheme = scheme.to_ascii_lowercase();
        let rest = rest.split('#').next().unwrap_or("");
        let (address, rest) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if address.contains('@') {
            return Err(bad("a user name is not supported"));
        }
        let (host, port) = match address.strip_prefix('[') {
            // IPv6
            Some(a) => {
                let (host, after) = a.split_once(']').ok_or_else(|| bad("`]` is missing"))?;
                match after.strip_prefix(':') {
                    None if !after.is_empty() => return Err(bad("the port is not correct")),
                    p => (host, p),
                }
            }
            None => match address.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (address, None),
            },
        };
        if host.is_empty() {
            return Err(bad("the host is missing"));
        }
        let port = match (port, scheme.as_str()) {
            (Some(p), _) => decimal(p)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p > 0)
                .ok_or_else(|| bad("the port is not correct"))?,
            (None, "http" | "ws") => 80,
            (None, "https" | "wss") => 443,
            (None, _) => 0,
        };
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        Ok(Url {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
            path: if path.is_empty() { "/" } else { path }.to_string(),
            query: query.to_string(),
        })
    }

    /// Where a redirection to `to` goes.
    fn join(&self, to: &str) -> Result<Url, String> {
        if to
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|s| s.contains(':'))
        {
            return Url::parse(to);
        }
        if let Some(rest) = to.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", self.scheme));
        }
        let folder = &self.path[..self.path.rfind('/').map_or(0, |i| i + 1)];
        let address = self.address();
        Url::parse(&if to.starts_with('/') {
            format!("{}://{address}{to}", self.scheme)
        } else if to.starts_with('?') {
            format!("{}://{address}{}{to}", self.scheme, self.path)
        } else {
            format!("{}://{address}{folder}{to}", self.scheme)
        })
    }

    /// The host, and the port if it is not the usual one.
    fn address(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let usual = matches!(
            (&*self.scheme, self.port),
            ("http", 80) | ("https", 443) | (_, 0)
        );
        if usual {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// Percent-encodes what `keep` refuses.
fn encode(text: &str, keep: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if keep(b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let mut digit = || char::from(bytes.next()?).to_digit(16);
        let n = digit()? * 16 + digit()?;
        out.push(u8::try_from(n).ok()?);
    }
    String::from_utf8(out).ok()
}

/// One HTTP exchange: status, headers and body of the answer.
fn exchange(
    method: &str,
    url: &Url,
    headers: &Headers,
    body: &str,
    limit: usize,
) -> Result<(i64, Headers, String), String> {
    if !["http", "https"].contains(&&*url.scheme) {
        return Err(format!(
            "`{}` addresses are not supported, only `http` and `https`",
            url.scheme
        ));
    }
    if !is_token(method) {
        return Err(format!("{method:?} is not an HTTP method"));
    }
    if !url.host.is_ascii() {
        return Err(format!("the host `{}` has letters outside ASCII", url.host));
    }
    let keep = |b: u8| b.is_ascii_graphic();
    let mut message = format!("{method} {}", encode(&url.path, keep));
    if !url.query.is_empty() {
        message.push_str(&format!("?{}", encode(&url.query, keep)));
    }
    message.push_str(" HTTP/1.1\r\n");
    if !has(headers, "host") {
        message.push_str(&format!("Host: {}\r\n", url.address()));
    }
    if !has(headers, "user-agent") {
        message.push_str("User-Agent: brique\r\n");
    }
    write_headers(&mut message, headers)?;
    if !body.is_empty() || ["POST", "PUT", "PATCH"].contains(&method) {
        message.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    message.push_str("Connection: close\r\n\r\n");
    message.push_str(body);
    let connection = Connection::open(&url.host, url.port)?;
    let received = Mutex::new(Vec::new());
    let mut c = if url.scheme == "https" {
        let encrypt = ENCRYPT.get().ok_or("`https` is not available here")?;
        let mut tls = encrypt(&url.host, connection.stream)?;
        tls.write_all(message.as_bytes())
            .and_then(|()| tls.flush())
            .map_err(|e| format!("cannot write: {}", problem(&e)))?;
        Reader {
            stream: tls,
            buffer: lock(&received),
        }
    } else {
        connection.send(message.as_bytes())?;
        connection.reader()
    };
    let (status, headers) = loop {
        let (line, headers) = c.http_head()?;
        let status = line
            .strip_prefix("HTTP/1.")
            .and_then(|l| l.split(' ').nth(1))
            .filter(|s| s.len() == 3)
            .and_then(decimal)
            .filter(|s| *s >= 100)
            .ok_or("the answer is not HTTP")?;
        // 1xx only announces the real answer
        if status >= 200 {
            break (status, headers);
        }
    };
    let body = if method == "HEAD" || status == 204 || status == 304 {
        Vec::new()
    } else if let Some(body) = c.http_body(&headers, limit)? {
        body
    } else {
        // it ends with the connection
        while c.fill()? {
            if c.buffer.len() > limit {
                return Err(format!(
                    "the HTTP body is larger than the limit of {limit} bytes"
                ));
            }
        }
        std::mem::take(&mut *c.buffer)
    };
    Ok((status as i64, headers, utf8(body)?))
}

/// `GET`, following redirections.
fn get(url: &str, limit: usize) -> Result<(i64, String), String> {
    let mut url = Url::parse(url)?;
    for _ in 0..=MAX_REDIRECTS {
        let (status, headers, body) = exchange("GET", &url, &Headers::new(), "", limit)?;
        match headers.get("location") {
            Some(to) if [301, 302, 303, 307, 308].contains(&status) => url = url.join(to)?,
            _ => return Ok((status, body)),
        }
    }
    Err(format!("more than {MAX_REDIRECTS} redirections"))
}

fn reason(status: i64) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Content Too Large",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        // the phrase may be empty
        _ => "",
    }
}

/// Method, path, query, headers and body.
type Request = (String, String, String, Headers, String);

fn read_request(connection: &Connection, limit: usize) -> Result<Request, String> {
    let (method, path, query, headers, body) = read_bytes(connection, |_| limit)?;
    Ok((method, path, query, headers, utf8(body)?))
}

/// A file that came in a form: the field, the name that the visitor gives to it,
/// where it is now and its size.
type Received = (String, String, String, i64);

/// As `read_request`. The files of a form go in `folder`, if the whole request has
/// at most `large` bytes; its other fields are written in the body as in a form
/// without files.
fn receive(
    connection: &Connection,
    limit: usize,
    folder: &str,
    large: usize,
) -> Result<(Request, Vec<Received>), String> {
    let with_files = |h: &Headers| h.get("content-type").and_then(|k| upload::boundary(k));
    let most = |h: &Headers| {
        if with_files(h).is_some() {
            large
        } else {
            limit
        }
    };
    let (method, path, query, headers, body) = read_bytes(connection, most)?;
    let Some(boundary) = with_files(&headers) else {
        return Ok(((method, path, query, headers, utf8(body)?), Vec::new()));
    };
    let mut form = String::new();
    let mut files: Vec<Received> = Vec::new();
    let mut keep = || {
        for p in upload::parts(&body, &boundary)? {
            let Some(name) = p.file else {
                let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
                let text = std::str::from_utf8(p.bytes).map_err(|_| "a field is not UTF-8 text")?;
                if !form.is_empty() {
                    form.push('&');
                }
                form.push_str(&encode(&p.name, plain));
                form.push('=');
                form.push_str(&encode(text, plain));
                if form.len() > limit {
                    return Err(too_large(limit));
                }
                continue;
            };
            // no file was chosen
            if name.is_empty() && p.bytes.is_empty() {
                continue;
            }
            let place = upload::keep(folder, p.bytes)?;
            let size = p.bytes.len() as i64;
            files.push((p.name, upload::short_name(&name), place, size));
        }
        Ok(())
    };
    if let Err(why) = keep() {
        for (_, _, place, _) in files {
            let _ = std::fs::remove_file(place);
        }
        return Err(why);
    }
    Ok(((method, path, query, headers, form), files))
}

fn too_large(limit: usize) -> String {
    format!("the HTTP body is larger than the limit of {limit} bytes")
}

/// A request whose body has at most as many bytes as `limit` says from its headers.
fn read_bytes(
    connection: &Connection,
    limit: impl Fn(&Headers) -> usize,
) -> Result<(String, String, String, Headers, Vec<u8>), String> {
    let mut c = connection.reader();
    let (line, headers) = c.http_head()?;
    let malformed = "the request is not HTTP";
    let words: Vec<&str> = line.split(' ').collect();
    let [method, target, version] = words[..] else {
        return Err(malformed.into());
    };
    let known = ["HTTP/1.0", "HTTP/1.1"].contains(&version);
    if !is_token(method) || !known || !target.starts_with(['/', '*']) {
        return Err(malformed.into());
    }
    let waits = headers
        .get("expect")
        .is_some_and(|e| e.eq_ignore_ascii_case("100-continue"));
    if waits && c.buffer.is_empty() {
        connection.send(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let limit = limit(&headers);
    let body = match c.http_body(&headers, limit) {
        Ok(body) => body.unwrap_or_default(),
        Err(why) => {
            // a browser only reads an answer once it has sent everything
            if why == too_large(limit) {
                let all = headers.get("content-length").and_then(|n| decimal(n));
                c.forget(all.filter(|n| *n / 8 <= limit).unwrap_or(0));
            }
            return Err(why);
        }
    };
    connection.head.store(method == "HEAD", Ordering::SeqCst);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Ok((
        method.to_string(),
        path.to_string(),
        query.to_string(),
        headers,
        body,
    ))
}

/// The bytes of an answer, or what is wrong with it.
fn answer(c: &Connection, status: i64, headers: &Headers, body: &str) -> Result<String, String> {
    let (mut message, with_body) = answer_start(c, status, headers, body.len() as u64)?;
    if with_body {
        message.push_str(body);
    }
    Ok(message)
}

/// What comes before the body, and whether it can have one.
fn answer_start(
    c: &Connection,
    status: i64,
    headers: &Headers,
    length: u64,
) -> Result<(String, bool), String> {
    if !(200..=599).contains(&status) {
        return Err(format!(
            "an HTTP status is between 200 and 599, not {status}"
        ));
    }
    let mut message = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    write_headers(&mut message, headers)?;
    let no_body = status == 204 || status == 304;
    if !no_body {
        if !has(headers, "content-type") {
            message.push_str("Content-Type: text/plain; charset=utf-8\r\n");
        }
        message.push_str(&format!("Content-Length: {length}\r\n"));
    }
    message.push_str("Connection: close\r\n\r\n");
    Ok((message, !no_body && !c.head.load(Ordering::SeqCst)))
}

fn string(s: String) -> Value {
    Value::Str(Rc::from(s))
}

fn map(headers: Headers) -> Value {
    Value::Map(Rc::new(
        headers
            .into_iter()
            .map(|(k, v)| (Key::Str(Rc::from(k)), string(v)))
            .collect(),
    ))
}

fn tuple(values: Vec<Value>) -> Value {
    Value::Tuple(Rc::from(values))
}

impl Stack<'_> {
    pub(crate) fn pop_socket(&mut self) -> Result<Rc<Socket>, Fault> {
        match self.pop()? {
            Value::Socket(s) => Ok(s),
            _ => Err(mismatch("expected a socket")),
        }
    }

    fn pop_headers(&mut self) -> Result<Headers, Fault> {
        let Value::Map(m) = self.pop()? else {
            return Err(mismatch("expected a map"));
        };
        m.iter()
            .map(|(k, v)| match (k, v) {
                (Key::Str(k), Value::Str(v)) => Ok((k.to_string(), v.to_string())),
                _ => Err(mismatch("expected a map of texts")),
            })
            .collect()
    }

    /// A port; `lowest` is 0 where that means "any free one".
    fn pop_port(&mut self, f: IoFn, lowest: u16) -> Result<u16, Fault> {
        let n = self.pop_int()?;
        u16::try_from(n)
            .ok()
            .filter(|p| *p >= lowest)
            .ok_or_else(|| {
                fault(
                    RuntimeErrorKind::Io,
                    format!(
                        "`{}`: a port is between {lowest} and 65535, not {n}",
                        f.name()
                    ),
                )
            })
    }

    /// The link with a worker on top of the stack, unless it is closed.
    pub(crate) fn pop_link(&mut self) -> Result<Result<Arc<Link>, String>, Fault> {
        let s = self.pop_socket()?;
        let open = s.open.borrow();
        Ok(match &*open {
            Some(Open::Worker(w)) => Ok(w.clone()),
            _ => Err("the link with the worker is closed".into()),
        })
    }

    /// The running program on top of the stack, unless it is closed.
    pub(crate) fn pop_process(&mut self) -> Result<Result<Arc<Process>, String>, Fault> {
        let s = self.pop_socket()?;
        let open = s.open.borrow();
        Ok(match &*open {
            Some(Open::Process(p)) => Ok(p.clone()),
            _ => Err("the program is closed".into()),
        })
    }

    /// The connection on top of the stack, unless it is closed.
    fn pop_connection(&mut self) -> Result<Result<Arc<Connection>, String>, Fault> {
        let s = self.pop_socket()?;
        let open = s.open.borrow();
        Ok(match &*open {
            Some(Open::Connection(c)) => Ok(c.clone()),
            _ => Err("the connection is closed".into()),
        })
    }

    /// Takes the arguments of a function that may wait from the stack; what is
    /// left to do can be done by any thread.
    pub(crate) fn job(&mut self, f: IoFn) -> Result<Job, Fault> {
        fn on(
            c: Result<Arc<Connection>, String>,
            f: impl FnOnce(&Connection) -> Result<Answer, String> + Send + 'static,
        ) -> Job {
            Box::new(move || f(&*c?))
        }
        fn connected(c: Connection) -> Answer {
            Answer::Open(SocketKind::Connection, Open::Connection(Arc::new(c)))
        }
        let limit = self.bounds.max_string_len;
        Ok(match f {
            IoFn::TcpConnect => {
                let port = self.pop_port(f, 1)?;
                let host = self.pop_str()?.to_string();
                Box::new(move || Connection::open(&host, port).map(connected))
            }
            IoFn::TcpListen => {
                let port = self.pop_port(f, 0)?;
                let host = self.pop_str()?.to_string();
                Box::new(move || {
                    let listener = TcpListener::bind((&*host, port))
                        .map_err(|e| format!("cannot listen on {host}:{port}: {e}"))?;
                    let open = Listening {
                        listener,
                        closed: AtomicBool::new(false),
                        waiting: AtomicUsize::new(0),
                        secure: None,
                    };
                    let open = Open::Listener(Arc::new(open));
                    Ok(Answer::Open(SocketKind::Listener, open))
                })
            }
            IoFn::TlsListen => {
                let key = self.pop_str()?.to_string();
                let certificate = self.pop_str()?.to_string();
                let port = self.pop_port(f, 0)?;
                let host = self.pop_str()?.to_string();
                Box::new(move || {
                    let make = SECURE.get().ok_or("`https` is not available here")?;
                    let secure = make(&certificate, &key)?;
                    let listener = TcpListener::bind((&*host, port))
                        .map_err(|e| format!("cannot listen on {host}:{port}: {e}"))?;
                    let open = Listening {
                        listener,
                        closed: AtomicBool::new(false),
                        waiting: AtomicUsize::new(0),
                        secure: Some(secure),
                    };
                    let open = Open::Listener(Arc::new(open));
                    Ok(Answer::Open(SocketKind::Listener, open))
                })
            }
            IoFn::TcpAccept => {
                let s = self.pop_socket()?;
                let listening = match &*s.open.borrow() {
                    Some(Open::Listener(l)) => Ok(l.clone()),
                    _ => Err("the listener is closed".to_string()),
                };
                Box::new(move || listening?.accept().map(connected))
            }
            IoFn::TcpRead => on(self.pop_connection()?, move |c| {
                c.reader().text(limit).map(Answer::Text)
            }),
            IoFn::TcpReadLine => on(self.pop_connection()?, move |c| {
                let line = c.reader().line(limit)?;
                String::from_utf8(line)
                    .map(Answer::Text)
                    .map_err(|_| "what was received is not UTF-8 text".into())
            }),
            IoFn::TcpWrite => {
                let text = self.pop_str()?.to_string();
                on(self.pop_connection()?, move |c| {
                    c.send(text.as_bytes()).map(|()| Answer::Unit)
                })
            }
            IoFn::UdpOpen => {
                let port = self.pop_port(f, 0)?;
                let host = self.pop_str()?.to_string();
                Box::new(move || {
                    let socket = UdpSocket::bind((&*host, port))
                        .and_then(|u| u.set_read_timeout(Some(TIMEOUT)).map(|()| u))
                        .map_err(|e| format!("cannot open {host}:{port}: {e}"))?;
                    let open = Messages {
                        socket,
                        closed: AtomicBool::new(false),
                        waiting: AtomicUsize::new(0),
                    };
                    Ok(Answer::Open(SocketKind::Udp, Open::Udp(Arc::new(open))))
                })
            }
            IoFn::UdpSend | IoFn::UdpReceive => {
                let to = if f == IoFn::UdpSend {
                    let text = self.pop_str()?.to_string();
                    let port = self.pop_port(f, 1)?;
                    Some((self.pop_str()?.to_string(), port, text))
                } else {
                    None
                };
                let s = self.pop_socket()?;
                let messages = match &*s.open.borrow() {
                    Some(Open::Udp(u)) => Ok(u.clone()),
                    _ => Err("the socket is closed".to_string()),
                };
                Box::new(move || {
                    let u = messages?;
                    let Some((host, port, text)) = to else {
                        return u.receive();
                    };
                    send_to(&u.socket, &host, port, text.as_bytes())
                        .map(|()| Answer::Unit)
                        .map_err(|e| format!("cannot send to {host}:{port}: {e}"))
                })
            }
            IoFn::HttpGet => {
                let url = self.pop_str()?.to_string();
                Box::new(move || {
                    get(&url, limit)
                        .map(|(status, body)| {
                            Answer::Tuple(vec![Answer::Int(status), Answer::Text(body)])
                        })
                        .map_err(|e| format!("cannot get `{url}`: {e}"))
                })
            }
            IoFn::HttpRequest => {
                let body = self.pop_str()?.to_string();
                let headers = self.pop_headers()?;
                let url = self.pop_str()?.to_string();
                let method = self.pop_str()?.to_string();
                Box::new(move || {
                    Url::parse(&url)
                        .and_then(|u| exchange(&method, &u, &headers, &body, limit))
                        .map(|(status, headers, body)| {
                            Answer::Tuple(vec![
                                Answer::Int(status),
                                Answer::Map(headers),
                                Answer::Text(body),
                            ])
                        })
                        .map_err(|e| format!("cannot {method} `{url}`: {e}"))
                })
            }
            IoFn::HttpRead => on(self.pop_connection()?, move |c| {
                let (method, path, query, headers, body) = read_request(c, limit)?;
                Ok(Answer::Tuple(vec![
                    Answer::Text(method),
                    Answer::Text(path),
                    Answer::Text(query),
                    Answer::Map(headers),
                    Answer::Text(body),
                ]))
            }),
            IoFn::HttpReceive => {
                let large = usize::try_from(self.pop_int()?).unwrap_or(0);
                let folder = self.pop_str()?.to_string();
                on(self.pop_connection()?, move |c| {
                    let ((method, path, query, headers, body), files) =
                        receive(c, limit, &folder, large)?;
                    let file = |(field, name, place, size)| {
                        Answer::Tuple(vec![
                            Answer::Text(field),
                            Answer::Text(name),
                            Answer::Text(place),
                            Answer::Int(size),
                        ])
                    };
                    Ok(Answer::Tuple(vec![
                        Answer::Text(method),
                        Answer::Text(path),
                        Answer::Text(query),
                        Answer::Map(headers),
                        Answer::Text(body),
                        Answer::List(files.into_iter().map(file).collect()),
                    ]))
                })
            }
            IoFn::HttpReply => {
                let body = self.pop_str()?.to_string();
                let headers = self.pop_headers()?;
                let status = self.pop_int()?;
                let s = self.pop_socket()?;
                let c = match &*s.open.borrow() {
                    Some(Open::Connection(c)) => Ok(c.clone()),
                    _ => Err("the connection is closed".to_string()),
                };
                // what is wrong with the answer is known at once, and another
                // can still be sent
                let message = c.and_then(|c| Ok((answer(&c, status, &headers, &body)?, c)));
                if message.is_ok() {
                    s.open.borrow_mut().take();
                }
                Box::new(move || {
                    let (message, c) = message?;
                    c.send(message.as_bytes())?;
                    // lets the other side read everything before the end
                    c.finish();
                    Ok(Answer::Unit)
                })
            }
            IoFn::HttpSendFile => {
                let path = self.pop_str()?.to_string();
                let headers = self.pop_headers()?;
                let status = self.pop_int()?;
                let s = self.pop_socket()?;
                let c = match &*s.open.borrow() {
                    Some(Open::Connection(c)) => Ok(c.clone()),
                    _ => Err("the connection is closed".to_string()),
                };
                // as above: a file that is not there can still be a 404
                let message = c.and_then(|c| {
                    let wrong = |e: std::io::Error| format!("cannot read `{path}`: {e}");
                    let file = std::fs::File::open(&path).map_err(wrong)?;
                    let about = file.metadata().map_err(wrong)?;
                    if !about.is_file() {
                        return Err(format!("cannot read `{path}`: it is not a file"));
                    }
                    let start = answer_start(&c, status, &headers, about.len())?;
                    Ok((start, file, about.len(), c))
                });
                if message.is_ok() {
                    s.open.borrow_mut().take();
                }
                Box::new(move || {
                    let ((start, with_body), file, length, c) = message?;
                    c.send(start.as_bytes())?;
                    if with_body {
                        // no more than was announced, if the file grows meanwhile
                        let mut file = file.take(length);
                        let mut chunk = vec![0; 64 * 1024];
                        loop {
                            let n = file
                                .read(&mut chunk)
                                .map_err(|e| format!("cannot read `{path}`: {e}"))?;
                            if n == 0 {
                                break;
                            }
                            c.send(&chunk[..n])?;
                        }
                    }
                    c.finish();
                    Ok(Answer::Unit)
                })
            }
            _ => return Err(mismatch("unknown operation")),
        })
    }

    pub(crate) fn net_call<W: Write + ?Sized>(
        &mut self,
        f: IoFn,
        out: &mut W,
    ) -> Result<(), Fault> {
        let value = match f {
            IoFn::Close => {
                let s = self.pop_socket()?;
                let open = s.open.borrow_mut().take();
                if let Some(open) = open {
                    open.wake();
                }
                Value::Unit
            }
            IoFn::LocalPort => {
                let s = self.pop_socket()?;
                let address = match &*s.open.borrow() {
                    Some(Open::Listener(l)) => l.listener.local_addr(),
                    Some(Open::Connection(c)) => c.stream.local_addr(),
                    Some(Open::Udp(u)) => u.socket.local_addr(),
                    Some(Open::Database(_) | Open::Process(_) | Open::Worker(_)) | None => {
                        Err(ErrorKind::NotConnected.into())
                    }
                };
                // 0: closed
                Value::Int(address.map_or(0, |a| i64::from(a.port())))
            }
            IoFn::RemoteAddress => {
                let s = self.pop_socket()?;
                let address = match &*s.open.borrow() {
                    Some(Open::Connection(c)) => c.stream.peer_addr().ok(),
                    _ => None,
                };
                // an IPv4 address that arrives on an IPv6 one is still itself;
                // empty: closed
                let text = address.map(|a| a.ip().to_canonical().to_string());
                string(text.unwrap_or_default())
            }
            IoFn::SetTimeout => {
                let n = self.pop_int()?;
                let s = self.pop_socket()?;
                let time = u64::try_from(n)
                    .ok()
                    .filter(|n| *n > 0)
                    .map(Duration::from_millis);
                let done = match &*s.open.borrow() {
                    Some(Open::Connection(c)) => c
                        .stream
                        .set_read_timeout(time)
                        .and_then(|()| c.stream.set_write_timeout(time)),
                    Some(Open::Udp(u)) => u.socket.set_read_timeout(time),
                    _ => Ok(()),
                };
                done.map_err(|e| {
                    fault(
                        RuntimeErrorKind::Io,
                        format!("`set_timeout` refused {n}: {e}"),
                    )
                })?;
                Value::Unit
            }
            IoFn::UrlParse => {
                let text = self.pop_str()?;
                let r = Url::parse(&text).map(|u| {
                    tuple(vec![
                        string(u.scheme),
                        string(u.host),
                        Value::Int(i64::from(u.port)),
                        string(u.path),
                        string(u.query),
                    ])
                });
                self.push_result(r);
                return Ok(());
            }
            IoFn::UrlEncode => {
                let text = self.pop_str()?;
                let keep = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
                self.text(encode(&text, keep))?
            }
            IoFn::UrlDecode => {
                let text = self.pop_str()?;
                let r = decode(&text)
                    .map(string)
                    .ok_or_else(|| format!("{text:?} is not correctly encoded"));
                self.push_result(r);
                return Ok(());
            }
            IoFn::UrlQuery => {
                let text = self.pop_str()?;
                // what is badly encoded stays as it is
                let plain = |t: &str| {
                    let t = t.replace('+', " ");
                    decode(&t).unwrap_or(t)
                };
                let mut found = Headers::new();
                for part in text.split('&').filter(|p| !p.is_empty()) {
                    let (name, v) = part.split_once('=').unwrap_or((part, ""));
                    found.entry(plain(name)).or_insert_with(|| plain(v));
                }
                if found.len() > self.bounds.max_collection_len {
                    return Err(self.bounds.too_large());
                }
                map(found)
            }
            _ => {
                let job = self.job(f)?;
                // what was printed must be visible before a wait
                crate::library::flush(out)?;
                self.push_result(job().map(Answer::into_value));
                return Ok(());
            }
        };
        self.stack.push(value);
        Ok(())
    }
}

/// To the first address of `host` of the same family as the socket.
fn send_to(u: &UdpSocket, host: &str, port: u16, bytes: &[u8]) -> std::io::Result<()> {
    let v4 = u.local_addr()?.is_ipv4();
    let to = (host, port)
        .to_socket_addrs()?
        .find(|a| a.is_ipv4() == v4)
        .ok_or(ErrorKind::AddrNotAvailable)?;
    u.send_to(bytes, to).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> (String, String, u16, String, String) {
        let u = Url::parse(text).unwrap();
        (u.scheme, u.host, u.port, u.path, u.query)
    }

    #[test]
    fn urls() {
        let expect = |s: &str, h: &str, p: u16, path: &str, q: &str| {
            (s.into(), h.into(), p, path.into(), q.into())
        };
        assert_eq!(url("http://a.cd"), expect("http", "a.cd", 80, "/", ""));
        assert_eq!(
            url("HTTPS://A.cd:8443/x/y?q=1?&r=é#part"),
            expect("https", "a.cd", 8443, "/x/y", "q=1?&r=é")
        );
        assert_eq!(url("http://a?b/c"), expect("http", "a", 80, "/", "b/c"));
        assert_eq!(url("http://[::1]:80/"), expect("http", "::1", 80, "/", ""));
        assert_eq!(url("ftp://a"), expect("ftp", "a", 0, "/", ""));
        for bad in [
            "",
            "a.cd",
            "/x",
            "://a",
            "1a://b",
            "http://",
            "http://:80",
            "http://a:0",
            "http://a:65536",
            "http://a:x",
            "http://a:",
            "http://a:+1",
            "http://u@a",
            "http://a b",
            "http://a/\r\nX: y",
            "http://[::1",
            "http://[::1]x",
        ] {
            assert!(Url::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn redirections() {
        let from = Url::parse("http://a:81/b/c?d").unwrap();
        for (to, want) in [
            ("https://x/y", "https://x/y"),
            ("//x/y", "http://x/y"),
            ("/y?z", "http://a:81/y?z"),
            ("y", "http://a:81/b/y"),
            ("?z", "http://a:81/b/c?z"),
            ("y?u=http://v", "http://a:81/b/y?u=http://v"),
        ] {
            assert_eq!(from.join(to), Url::parse(want), "{to}");
        }
    }

    #[test]
    fn encoding() {
        assert_eq!(decode("a%20b%C3%A9+%2f").unwrap(), "a bé+/");
        for bad in ["%", "%4", "%zz", "%+1", "%FF", "%é"] {
            assert_eq!(decode(bad), None, "{bad}");
        }
    }

    /// What a connection that receives `bytes`, then the end, makes of them.
    fn received<T>(bytes: &[u8], f: impl FnOnce(&Connection) -> T) -> T {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut a = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let c = Connection::new(listener.accept().unwrap().0).unwrap();
        a.write_all(bytes).unwrap();
        a.shutdown(std::net::Shutdown::Write).unwrap();
        f(&c)
    }

    #[test]
    fn requests() {
        let read = |text: &str| received(text.as_bytes(), |c| read_request(c, 100));
        let (method, path, query, headers, body) = read(
            "POST /a%20b?c=d HTTP/1.1\r\nHost: x\r\nA: 1\r\na:  2 \r\nContent-Length: 3\r\n\r\nété",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        // three bytes hold only `ét`
        assert_eq!(
            (&*method, &*path, &*query, &*body),
            ("POST", "/a%20b", "c=d", "ét")
        );
        assert_eq!(headers["a"], "1, 2");
        let chunked = "PUT / HTTP/1.1\nTransfer-Encoding: Chunked\n\n3;x=y\r\nabc\r\nA\r\n0123456789\r\n0\r\nT: u\r\n\r\n";
        assert_eq!(read(chunked).unwrap().4, "abc0123456789");
        for bad in [
            "",
            "GET / HTTP/1.1\r\n",
            "GET / HTTP/1.1\r\nHost: x",
            "GET /\r\n\r\n",
            "GET / HTTP/2\r\n\r\n",
            "GET  / HTTP/1.1\r\n\r\n",
            "GET http://a/ HTTP/1.1\r\n\r\n",
            "G(T / HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\nno colon\r\n\r\n",
            "GET / HTTP/1.1\r\n folded: x\r\n\r\n",
            "GET / HTTP/1.1\r\nHost : x\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nabc",
            "POST / HTTP/1.1\r\nContent-Length: 101\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: +1\r\n\r\na",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n+1\r\na\r\n0\r\n\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\na",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nab\r\n0\r\n\r\n",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n",
        ] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
        let long = format!("GET / HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(20_000));
        assert!(read(&long).is_err());
    }

    #[test]
    fn text_is_not_cut_inside_a_character() {
        received("aé".as_bytes(), |c| {
            let mut c = c.reader();
            c.fill().unwrap();
            let last = c.buffer.pop().unwrap();
            assert_eq!(c.text(10).unwrap(), "a");
            c.buffer.push(last);
            assert_eq!(c.text(10).unwrap(), "é");
            assert_eq!(c.text(10).unwrap_err(), END);
        });
        received(b"\xff", |c| {
            assert!(c.reader().text(10).unwrap_err().contains("UTF-8"))
        });
        received(b"a\r\n\nlast", |c| {
            let mut c = c.reader();
            assert_eq!(c.line(10).unwrap(), b"a");
            assert_eq!(c.line(10).unwrap(), b"");
            assert_eq!(c.line(10).unwrap(), b"last");
            assert_eq!(c.line(10).unwrap_err(), END);
        });
        received(&[b'x'; 100], |c| assert!(c.reader().line(10).is_err()));
    }

    #[test]
    fn headers_cannot_add_lines() {
        let write = |name: &str, text: &str| {
            let mut out = String::new();
            let h = Headers::from([(name.to_string(), text.to_string())]);
            write_headers(&mut out, &h).map(|()| out)
        };
        assert_eq!(write("X-A", "é b").unwrap(), "X-A: é b\r\n");
        for (name, text) in [
            ("A", "b\r\nC: d"),
            ("A", "b\nc"),
            ("A: b\r\nC", "d"),
            ("", "x"),
            ("Content-length", "3"),
        ] {
            assert!(write(name, text).is_err(), "{name:?}");
        }
    }
}
