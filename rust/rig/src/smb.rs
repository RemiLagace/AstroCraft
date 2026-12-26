//! Lire un dossier partagé en réseau (SMB 2), sans mot de passe et sans jamais rien y écrire.
//!
//! Un télescope intelligent partage ainsi ses photos. Le client du système ne suffit pas : Windows refuse d'emblée un
//! partage sans mot de passe, et Android n'en a pas. Seul le nécessaire est écrit ici : ouvrir le partage, lister un
//! dossier, lire un fichier.

use crate::http::connect;
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const PORT: u16 = 445;
const TIMEOUT: Duration = Duration::from_secs(15);
const CHUNK: u32 = 1 << 20; // lu d'un coup : en Wi-Fi, chaque aller-retour peut prendre 0,1 s
const MAX_REPLY: usize = CHUNK as usize + 65536;
const MAX_ENTRIES: usize = 50_000; // par dossier

const NEGOTIATE: u16 = 0;
const SESSION_SETUP: u16 = 1;
const TREE_CONNECT: u16 = 3;
const CREATE: u16 = 5;
const CLOSE: u16 = 6;
const READ: u16 = 8;
const QUERY_DIRECTORY: u16 = 14;

const PENDING: u32 = 0x103;
const MORE_PROCESSING: u32 = 0xC000_0016;
const NO_MORE_FILES: u32 = 0x8000_0006;
const END_OF_FILE: u32 = 0xC000_0011;
const LARGE_MTU: u32 = 4;
const EPOCH: f64 = 11_644_473_600.0; // secondes entre 1601 (Windows) et 1970

pub enum Fault {
    /// Le serveur refuse : code NT
    Refused(u32),
    /// Connexion perdue, ou réponse incompréhensible
    Lost(io::Error),
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Fault {
        Fault::Lost(e)
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Fault::Refused(status) => write!(f, "refus 0x{status:08x}"),
            Fault::Lost(e) => e.fmt(f),
        }
    }
}

type Result<T> = std::result::Result<T, Fault>;

fn unreadable() -> Fault {
    Fault::Lost(io::Error::new(ErrorKind::InvalidData, "réponse illisible"))
}

pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    pub modified: f64, // secondes depuis 1970
}

/// Message en construction : entiers petit-boutistes à la suite.
#[derive(Default)]
struct Message(Vec<u8>);

impl Message {
    fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn u16(self, v: u16) -> Self {
        self.bytes(&v.to_le_bytes())
    }
    fn u32(self, v: u32) -> Self {
        self.bytes(&v.to_le_bytes())
    }
    fn u64(self, v: u64) -> Self {
        self.bytes(&v.to_le_bytes())
    }
    fn bytes(mut self, v: &[u8]) -> Self {
        self.0.extend_from_slice(v);
        self
    }
}

/// `count` octets d'une réponse : jamais au-delà de sa fin.
fn slice(m: &[u8], at: usize, count: usize) -> Result<&[u8]> {
    at.checked_add(count).and_then(|end| m.get(at..end)).ok_or_else(unreadable)
}

fn number(m: &[u8], at: usize, count: usize) -> Result<u64> {
    Ok(slice(m, at, count)?.iter().rev().fold(0, |sum, b| sum << 8 | *b as u64))
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Premier message NTLM : ce que l'on sait faire.
fn hello() -> Vec<u8> {
    Message::default().bytes(b"NTLMSSP\0").u32(1).u32(0x0008_0205).bytes(&[0; 16]).0
}

/// Dernier message NTLM : personne, sans nom ni mot de passe.
fn nobody() -> Vec<u8> {
    let start = Message::default().bytes(b"NTLMSSP\0").u32(3).u16(1).u16(1).u32(64);
    (0..5).fold(start, |m, _| m.u16(0).u16(0).u32(65)).u32(0x0008_0A05).u8(0).0
}

/// Un partage ouvert, fermé quand on le lâche.
pub struct Share {
    link: TcpStream,
    message: u64,
    session: u64,
    tree: u32,
    credits: i64,
    most: u32, // octets par lecture
}

impl Share {
    pub fn open(host: &str, name: &str, port: u16) -> Result<Share> {
        let link = connect(host, port, TIMEOUT)?;
        link.set_read_timeout(Some(TIMEOUT))?;
        link.set_write_timeout(Some(TIMEOUT))?;
        link.set_nodelay(true)?;
        let mut share = Share { link, message: 0, session: 0, tree: 0, credits: 1, most: 65536 };

        let r = share.ask(NEGOTIATE, Message::default().u16(36).u16(2).u16(1).u16(0).u32(LARGE_MTU)
            .bytes(b"AstroCraft\0\0\0\0\0\0").u64(0).u16(0x0202).u16(0x0210), &[0], 0)?.1;
        if !matches!(number(&r, 68, 2)?, 0x0202 | 0x0210) {
            return Err(unreadable());
        }
        let chunk = if number(&r, 88, 4)? as u32 & LARGE_MTU != 0 { CHUNK } else { 65536 };
        share.most = chunk.min((number(&r, 96, 4)? as u32).max(4096));
        for (token, accept) in [(hello(), MORE_PROCESSING), (nobody(), 0)] {
            share.ask(SESSION_SETUP, Message::default().u16(25).u8(0).u8(1).u32(0).u32(0).u16(88)
                .u16(token.len() as u16).u64(0).bytes(&token), &[accept], 0)?;
        }
        let path = utf16(&format!("\\\\{host}\\{name}"));
        share.ask(TREE_CONNECT, Message::default().u16(9).u16(0).u16(72).u16(path.len() as u16).bytes(&path), &[0], 0)?;
        Ok(share)
    }

    /// (statut, message entier avec son en-tête). `size` : octets attendus en réponse.
    fn ask(&mut self, command: u16, body: Message, accept: &[u32], size: u32) -> Result<(u32, Vec<u8>)> {
        let charge = size.div_ceil(65536).max(1) as u16;
        let mine = self.message;
        self.message += charge as u64;
        self.credits -= charge as i64;
        let sent = Message::default().bytes(&(64 + body.0.len() as u32).to_be_bytes())
            .bytes(b"\xfeSMB").u16(64).u16(charge).u32(0).u16(command).u16(64).u32(0).u32(0).u64(mine)
            .u32(0xFEFF).u32(self.tree).u64(self.session).bytes(&[0; 16]).bytes(&body.0);
        self.link.write_all(&sent.0)?;
        loop {
            let mut length = [0; 4];
            self.link.read_exact(&mut length)?;
            let length = u32::from_be_bytes(length) as usize;
            if !(64..=MAX_REPLY).contains(&length) {
                return Err(unreadable());
            }
            let mut r = vec![0; length];
            self.link.read_exact(&mut r)?;
            if !r.starts_with(b"\xfeSMB") {
                return Err(unreadable());
            }
            let status = number(&r, 8, 4)? as u32;
            self.credits += number(&r, 14, 2)? as i64;
            if number(&r, 24, 8)? != mine || status == PENDING {
                continue; // « j'y travaille » : la suite arrive
            }
            if number(&r, 12, 2)? as u16 != command {
                return Err(unreadable());
            }
            if !accept.contains(&status) {
                return Err(Fault::Refused(status));
            }
            match command {
                SESSION_SETUP => self.session = number(&r, 40, 8)?,
                TREE_CONNECT => self.tree = number(&r, 36, 4)? as u32,
                _ => {}
            }
            return Ok((status, r));
        }
    }

    /// Ouvre pour lire seulement : (poignée, taille).
    fn create(&mut self, path: &str, folder: bool) -> Result<(Vec<u8>, u64)> {
        let name = utf16(path);
        let body = Message::default().u16(57).u8(0).u8(0).u32(2).u64(0).u64(0)
            .u32(0x0010_0081).u32(0) // lire le contenu et les attributs
            .u32(7).u32(1) // sans gêner le télescope ; seulement si le fichier existe
            .u32(if folder { 0x21 } else { 0x40 }).u16(120).u16(name.len() as u16).u32(0).u32(0)
            .bytes(if name.is_empty() { &[0] } else { &name });
        let r = self.ask(CREATE, body, &[0], 0)?.1;
        Ok((slice(&r, 128, 16)?.to_vec(), number(&r, 112, 8)?))
    }

    fn release(&mut self, handle: &[u8]) -> Result<()> {
        self.ask(CLOSE, Message::default().u16(24).u16(0).u32(0).bytes(handle), &[0], 0).map(|_| ())
    }

    /// Contenu d'un dossier (`MyWorks\M 31`), dans l'ordre des noms.
    pub fn entries(&mut self, path: &str) -> Result<Vec<Entry>> {
        let (handle, _) = self.create(path, true)?;
        let (mut out, star) = (Vec::new(), utf16("*"));
        loop {
            let body = Message::default().u16(33).u8(1).u8(0).u32(0).bytes(&handle).u16(96)
                .u16(star.len() as u16).u32(65536).bytes(&star);
            let (status, r) = self.ask(QUERY_DIRECTORY, body, &[0, NO_MORE_FILES], 0)?;
            if status == NO_MORE_FILES {
                break;
            }
            let data = slice(&r, number(&r, 66, 2)? as usize, number(&r, 68, 4)? as usize)?;
            let mut at = 0;
            loop {
                let raw = slice(data, at + 64, number(data, at + 60, 4)? as usize)?;
                let letters: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let name = String::from_utf16_lossy(&letters);
                if name != "." && name != ".." {
                    out.push(Entry {
                        name,
                        folder: number(data, at + 56, 4)? & 0x10 != 0,
                        size: number(data, at + 40, 8)?,
                        modified: number(data, at + 24, 8)? as f64 / 1e7 - EPOCH,
                    });
                }
                if out.len() > MAX_ENTRIES {
                    return Err(unreadable());
                }
                match number(data, at, 4)? as usize {
                    0 => break,
                    next => at += next,
                }
            }
        }
        self.release(&handle)?;
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Donne le fichier à `take`, morceau par morceau. Coupé avant la fin annoncée, il rend une erreur.
    pub fn read<E: From<Fault>>(&mut self, path: &str, mut take: impl FnMut(&[u8]) -> std::result::Result<(), E>)
                                -> std::result::Result<(), E> {
        let (handle, size) = self.create(path, false)?;
        let mut done = 0;
        while done < size {
            // Le serveur n'accepte une grande lecture que s'il a donné assez de crédits
            let allowed = self.credits.clamp(1, 1024) as u32 * 65536;
            let count = (self.most.min(allowed) as u64).min(size - done) as u32;
            let body = Message::default().u16(49).u8(80).u8(0).u32(count).u64(done).bytes(&handle).u32(1)
                .u32(0).u32(0).u16(0).u16(0).u8(0);
            let (status, r) = self.ask(READ, body, &[0, END_OF_FILE], count)?;
            let start = number(&r, 66, 1)? as usize;
            let length = if status == 0 { number(&r, 68, 4)? as usize } else { 0 };
            if length == 0 || length > count as usize {
                return Err(unreadable().into());
            }
            take(slice(&r, start, length)?)?;
            done += length as u64;
        }
        Ok(self.release(&handle)?)
    }
}
