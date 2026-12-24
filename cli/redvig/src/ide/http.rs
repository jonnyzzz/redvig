//! The HTTP client for the plugin's API: one request per connection to 127.0.0.1.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// The end of a response body, plain or chunked.
struct Body {
    from: BufReader<TcpStream>,
    chunked: bool,
    /// Bytes left in the body, or in the current chunk.
    left: u64,
    done: bool,
}

pub struct Response {
    pub status: u16,
    pub body: Box<dyn BufRead>,
}

/// `url` is the base from a port file; only loopback URLs are accepted, since
/// the token goes with every request. `silence` limits the wait for more data.
pub fn request(url: &str, token: &str, method: &str, path: &str, body: &[u8], silence: Duration) -> io::Result<Response> {
    let invalid = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let port = url.strip_prefix("http://127.0.0.1:").map(|p| p.trim_end_matches('/'));
    let port: u16 = port.and_then(|p| p.parse().ok()).ok_or_else(|| invalid("not a loopback URL"))?;
    if token.bytes().any(|b| !b.is_ascii_graphic()) {
        return Err(invalid("a malformed token"));
    }
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(2))?;
    stream.set_read_timeout(Some(silence))?;
    stream.set_write_timeout(Some(silence))?;
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;

    let mut from = BufReader::new(stream);
    let status = line(&mut from)?.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| invalid("not HTTP"))?;
    let (mut chunked, mut left) = (false, 0);
    loop {
        let header = line(&mut from)?.to_ascii_lowercase();
        let Some((name, value)) = header.split_once(':') else { break };
        match name {
            "transfer-encoding" => chunked = value.trim() == "chunked",
            "content-length" => left = value.trim().parse().map_err(|_| invalid("a bad Content-Length"))?,
            _ => {}
        }
    }
    let body = Body { from, chunked, left: if chunked { 0 } else { left }, done: false };
    Ok(Response { status, body: Box::new(BufReader::new(body)) })
}

/// One line of the head, without its end. A line is never long.
fn line(from: &mut impl BufRead) -> io::Result<String> {
    let mut out = String::new();
    if from.take(1 << 16).read_line(&mut out)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(out.trim_end().to_string())
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.chunked && self.left == 0 && !self.done {
            let mut size = line(&mut self.from)?;
            if size.is_empty() {
                // The line end after the previous chunk.
                size = line(&mut self.from)?;
            }
            let size = size.split(';').next().unwrap_or_default().trim();
            self.left = u64::from_str_radix(size, 16).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
            self.done = self.left == 0;
        }
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let most = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.from.read(&mut buf[..most])?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= n as u64;
        Ok(n)
    }
}
