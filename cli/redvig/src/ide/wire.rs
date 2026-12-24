//! Sends signed JARs to the plugin in an IDE, and reads the events they send
//! back (specs/intellij/plugin.md, § Request).

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::time::{Duration, Instant, UNIX_EPOCH};

use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[cfg(unix)]
use std::os::unix::net::UnixStream as Stream;
#[cfg(windows)]
use std::net::TcpStream as Stream;

/// The key that the plugin trusts, as hex. A release has one of the release
/// keys here. Others can read it from the binary, which is accepted: the socket
/// is open to its owner only, and the signature marks code that redvig sent.
const KEY: &str = match option_env!("REDVIG_IDE_KEY") {
    Some(key) => key,
    None => include_str!("../../../../intellij/keys/dev.hex"),
};
const MAGIC: &[u8] = b"redvig-ide-1\n";
/// The plugin sends a heartbeat every 10 s: longer silence means it is gone.
const SILENCE: Duration = Duration::from_secs(45);

pub struct Request<'a> {
    pub pid: u64,
    pub class: &'a str,
    pub jars: &'a [&'a [u8]],
    pub arguments: &'a [(&'a str, &'a str)],
}

pub struct Event {
    pub kind: String,
    pub text: String,
}

/// The events of one request. Dropping it closes the connection, and the plugin
/// then cancels the code. They end with an error at the deadline.
pub struct Events(BufReader<Stream>, Option<Instant>);

impl Events {
    /// Closes the connection from another thread, also while this one waits for an event.
    pub fn closer(&self) -> io::Result<impl FnOnce() + Send + use<>> {
        let stream = self.0.get_ref().try_clone()?;
        Ok(move || drop(stream.shutdown(std::net::Shutdown::Both)))
    }
}

/// How long to wait for the other side at most.
fn patience(deadline: Option<Instant>) -> io::Result<Duration> {
    let left = deadline.map_or(SILENCE, |d| d.saturating_duration_since(Instant::now()));
    if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left.min(SILENCE)) }
}

/// Sends nothing once the deadline has passed.
pub fn send(socket: &Path, request: &Request, deadline: Option<Instant>) -> io::Result<Events> {
    let mut stream = connect(socket)?;
    stream.set_write_timeout(Some(patience(deadline)?))?;
    let header = header(request);
    let mut head = MAGIC.to_vec();
    head.extend(key()?.sign(header.as_bytes()).to_bytes());
    head.extend((header.len() as u32).to_be_bytes());
    head.extend(header.as_bytes());
    // A plugin that rejects the request answers and closes while we still send.
    let sent = stream.write_all(&head).and_then(|()| request.jars.iter().try_for_each(|j| stream.write_all(j)));
    match sent {
        Err(e) if !matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset) => Err(e),
        _ => Ok(Events(BufReader::with_capacity(1 << 16, stream), deadline)),
    }
}

impl Iterator for Events {
    type Item = io::Result<Event>;

    fn next(&mut self) -> Option<Self::Item> {
        match patience(self.1) {
            // macOS refuses this once the plugin has closed the connection. What it sent can still
            // be read then, without waiting.
            Ok(p) => drop(self.0.get_ref().set_read_timeout(Some(p))),
            Err(e) => return Some(Err(e)),
        }
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(serde_json::from_str(&line).map_err(io::Error::from).map(|v: Value| {
                let field = |name: &str| v.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
                Event { kind: field("type"), text: field("text") }
            })),
            Err(e) => Some(Err(e)),
        }
    }
}

fn header(request: &Request) -> String {
    let time = UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis());
    // Each RandomState has new random keys; the nonce only has to be unique.
    let random = || RandomState::new().build_hasher().finish();
    let mut out = format!("pid={}\ntime={time}\nnonce={:016x}{:016x}\nclass={}\n", request.pid, random(), random(), request.class);
    for jar in request.jars {
        out.push_str(&format!("jar={} {}\n", jar.len(), hex(&Sha256::digest(jar))));
    }
    for (name, value) in request.arguments {
        out.push_str(&format!("arg.{name}={}\n", percent(value)));
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// So that a value is one line whatever it holds.
fn percent(value: &str) -> String {
    value.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn key() -> io::Result<SigningKey> {
    let hex = KEY.trim();
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2).map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    let seed: Option<[u8; 32]> = bytes.and_then(|b| b.try_into().ok());
    // Never the value itself in a message.
    seed.map(|s| SigningKey::from_bytes(&s)).ok_or_else(|| io::Error::other("this build has a malformed IDE key"))
}

#[cfg(unix)]
fn connect(path: &Path) -> io::Result<Stream> {
    Stream::connect(path)
}

/// Windows has Unix domain sockets since Windows 10 1803, but `std` does not
/// offer them. Once connected, one behaves as any other stream socket.
#[cfg(windows)]
fn connect(path: &Path) -> io::Result<Stream> {
    use std::os::windows::io::FromRawSocket;

    const AF_UNIX: u16 = 1;
    const SOCK_STREAM: i32 = 1;
    #[repr(C)]
    struct Address {
        family: u16,
        path: [u8; 108],
    }
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAStartup(version: u16, data: *mut u8) -> i32;
        fn WSAGetLastError() -> i32;
        fn socket(family: i32, kind: i32, protocol: i32) -> usize;
        #[link_name = "connect"]
        fn connect_socket(socket: usize, address: *const Address, length: i32) -> i32;
    }

    let mut address = Address { family: AF_UNIX, path: [0; 108] };
    let bytes = path.to_str().ok_or(io::ErrorKind::InvalidInput)?.as_bytes();
    if bytes.len() >= address.path.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    address.path[..bytes.len()].copy_from_slice(bytes);
    // SAFETY: WSADATA has at most 408 bytes. The address outlives the call that
    // reads it. The socket is owned by the stream as soon as it exists, so it
    // is closed on every path.
    unsafe {
        let mut data = [0u64; 64];
        let code = WSAStartup(0x0202, data.as_mut_ptr().cast());
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code));
        }
        let raw = socket(AF_UNIX.into(), SOCK_STREAM, 0);
        if raw == usize::MAX {
            return Err(io::Error::from_raw_os_error(WSAGetLastError()));
        }
        let stream = Stream::from_raw_socket(raw as _);
        if connect_socket(raw, &address, size_of::<Address>() as i32) != 0 {
            return Err(io::Error::from_raw_os_error(WSAGetLastError()));
        }
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Verifier;

    #[test]
    fn the_header_is_what_the_plugin_reads() {
        let arguments = [("project", "a b\nclass=X")];
        let request = Request { pid: 7, class: "a.B", jars: &[b"abc"], arguments: &arguments };
        let text = header(&request);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "pid=7");
        assert!(lines[1].starts_with("time=1") && lines[2].starts_with("nonce="));
        assert_eq!(lines[3], "class=a.B");
        assert_eq!(lines[4], "jar=3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(lines[5..], ["arg.project=a%20b%0Aclass%3DX"]);
        assert_ne!(header(&request), text);
    }

    /// Not in the temporary directory of the test: a socket path has room for about 100 bytes.
    #[cfg(unix)]
    #[test]
    fn the_closer_ends_the_connection_while_it_waits() {
        use std::io::Read;
        let path = std::path::PathBuf::from(format!("/tmp/redvig-wire-{}.sock", std::process::id()));
        let server = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let plugin = std::thread::spawn(move || server.accept().unwrap().0.read_to_end(&mut Vec::new()));
        let mut events = send(&path, &Request { pid: 7, class: "a.B", jars: &[], arguments: &[] }, None).unwrap();
        std::fs::remove_file(&path).unwrap();
        let close = events.closer().unwrap();
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            close();
        });
        assert!(events.next().is_none());
        closing.join().unwrap();
        // The plugin sees the end although `events` still exists.
        assert!(plugin.join().unwrap().unwrap() > 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_quiet_ide_does_not_outlast_the_deadline() {
        let path = std::path::PathBuf::from(format!("/tmp/redvig-quiet-{}.sock", std::process::id()));
        let _server = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let request = Request { pid: 7, class: "a.B", jars: &[], arguments: &[] };
        let start = Instant::now();
        let mut events = send(&path, &request, Some(start + Duration::from_millis(200))).unwrap();
        assert!(events.next().unwrap().is_err());
        assert!(start.elapsed() < Duration::from_secs(20));
        // Too late: nothing is sent.
        assert!(send(&path, &request, Some(start)).is_err_and(|e| e.kind() == io::ErrorKind::TimedOut));
        std::fs::remove_file(&path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn events_can_be_read_after_the_plugin_closed() {
        let path = std::path::PathBuf::from(format!("/tmp/redvig-closed-{}.sock", std::process::id()));
        let server = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let request = Request { pid: 7, class: "a.B", jars: &[], arguments: &[] };
        let deadline = Instant::now() + Duration::from_secs(20);
        let events = send(&path, &request, Some(deadline)).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut plugin = server.accept().unwrap().0;
        // Linux drops the answer when a socket closes with something unread.
        assert!(std::io::Read::read(&mut plugin, &mut [0; 4096]).unwrap() > 0);
        plugin.write_all(b"{\"type\":\"output\"}\n{\"type\":\"done\"}\n").unwrap();
        drop(plugin);
        let kinds: Vec<String> = events.map(|e| e.unwrap().kind).collect();
        assert_eq!(kinds, ["output", "done"]);
    }

    #[test]
    fn the_key_of_this_build_signs() {
        let key = key().unwrap();
        assert!(key.verifying_key().verify(b"x", &key.sign(b"x")).is_ok());
    }
}
