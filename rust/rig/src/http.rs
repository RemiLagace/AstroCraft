//! HTTP/1.1 tout simple, pour le réseau local : une connexion par requête.
//!
//! Lent d'une milliseconde, mais sans surprise avec les petits serveurs embarqués qui raccrochent.

use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const MAX_HEAD: u64 = 64_000;

pub struct Answer {
    pub status: u16,
    pub kind: String, // Content-Type
    pub body: Vec<u8>,
}

fn bad(text: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, text)
}

/// Délai dépassé, à la connexion ou en attendant la réponse.
pub fn timed_out(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

/// Essaie chaque adresse de l'ordinateur demandé.
pub fn connect(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let mut last = io::Error::from(ErrorKind::NotFound);
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(link) => return Ok(link),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Champs d'un formulaire, codés pour une adresse.
pub fn form(fields: &[(&str, String)]) -> String {
    let code = |text: &str| {
        text.bytes().fold(String::new(), |mut out, b| {
            match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
            out
        })
    };
    fields.iter().map(|(k, v)| format!("{}={}", code(k), code(v))).collect::<Vec<_>>().join("&")
}

fn line(from: &mut impl BufRead) -> io::Result<String> {
    let mut raw = Vec::new();
    from.take(MAX_HEAD).read_until(b'\n', &mut raw)?;
    if raw.pop() != Some(b'\n') {
        return Err(bad("réponse coupée"));
    }
    Ok(String::from_utf8_lossy(&raw).trim_end().to_string())
}

/// `alive(taille)` est appelé à chaque morceau reçu : il peut abandonner le transfert.
pub fn request(host: &str, port: u16, method: &str, path: &str, accept: &str, body: Option<&str>, timeout: Duration,
               limit: u64, alive: &mut dyn FnMut(usize) -> io::Result<()>) -> io::Result<Answer> {
    let mut link = connect(host, port, timeout)?;
    link.set_read_timeout(Some(timeout))?;
    link.set_write_timeout(Some(timeout))?;
    link.set_nodelay(true)?;
    let name = if host.contains(':') { format!("[{host}]") } else { host.to_string() };
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: {name}:{port}\r\nAccept-Encoding: identity\r\n\
                            Accept: {accept}\r\nConnection: close\r\n");
    if let Some(body) = body {
        text += &format!("Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n", body.len());
    }
    text += "\r\n";
    text += body.unwrap_or("");
    link.write_all(text.as_bytes())?;

    let mut from = BufReader::with_capacity(1 << 18, link);
    let (status, kind, length, chunked) = loop {
        let first = line(&mut from)?;
        let status: u16 = first
            .strip_prefix("HTTP/1.")
            .and_then(|rest| rest.split_whitespace().nth(1)?.parse().ok())
            .ok_or_else(|| bad("ce n'est pas du HTTP"))?;
        let (mut kind, mut length, mut chunked, mut size) = (String::new(), None, false, 0);
        loop {
            let text = line(&mut from)?;
            size += text.len() as u64;
            if size > MAX_HEAD {
                return Err(bad("en-tête trop long"));
            }
            if text.is_empty() {
                break;
            }
            let Some((key, value)) = text.split_once(':') else { continue };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "content-type" => kind = value.to_string(),
                "content-length" => length = Some(value.parse::<u64>().map_err(|_| bad("longueur illisible"))?),
                "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
                _ => {}
            }
        }
        if status >= 200 {
            break (status, kind, length, chunked);
        }
    };
    alive(0)?;

    let mut out = Vec::new();
    if chunked {
        loop {
            let size = line(&mut from)?;
            let size = size.split(';').next().unwrap_or("").trim();
            let size = u64::from_str_radix(size, 16).map_err(|_| bad("morceau illisible"))?;
            if size == 0 {
                break;
            }
            take(&mut from, Some(size), &mut out, limit, alive)?;
            line(&mut from)?;
        }
    } else {
        take(&mut from, length, &mut out, limit, alive)?;
    }
    Ok(Answer { status, kind, body: out })
}

/// Lit `length` octets, ou jusqu'à ce que le serveur raccroche.
fn take(from: &mut impl Read, length: Option<u64>, out: &mut Vec<u8>, limit: u64,
        alive: &mut dyn FnMut(usize) -> io::Result<()>) -> io::Result<()> {
    let end = length.map(|n| n.saturating_add(out.len() as u64));
    if end.is_some_and(|e| e > limit) {
        return Err(bad("réponse trop longue"));
    }
    let mut chunk = vec![0; 1 << 18];
    loop {
        let left = end.map_or(chunk.len() as u64, |e| e - out.len() as u64).min(chunk.len() as u64) as usize;
        if left == 0 {
            return Ok(());
        }
        let n = match from.read(&mut chunk[..left]) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            return if end.is_some() { Err(bad("réponse coupée")) } else { Ok(()) };
        }
        out.extend_from_slice(&chunk[..n]);
        if out.len() as u64 > limit {
            return Err(bad("réponse trop longue"));
        }
        alive(out.len())?;
    }
}
