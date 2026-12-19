// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! A TLS client. TLS 1.3 (RFC 8446) with X25519, or P-256 when the server asks for it by a HelloRetryRequest, then
//! TLS_CHACHA20_POLY1305_SHA256 or TLS_AES_128_GCM_SHA256. TLS 1.2 (RFC 5246) for servers that speak nothing newer:
//! ECDHE with X25519 or P-256 (RFC 8422), the extended master secret (RFC 7627), and ChaCha20-Poly1305 (RFC 7905) or
//! AES-128-GCM (RFC 5288); a TLS 1.2 answer that carries the downgrade mark of RFC 8446, 4.1.3, is refused.
//!
//! **The server's certificate is not checked yet.** The connection is encrypted and its handshake is checked
//! (the server's Finished message must match), but nothing proves that the server is the site it claims to be, so
//! someone on the path could stand in for it. Checking the certificate chain is the next step (README.md).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::aes::AesGcm;
use crate::chacha;
use crate::p256;
use crate::sha256::{expand_label, hkdf_extract, hmac, prf, sha256};
use crate::x25519::{public_key, x25519};

pub const CHACHA20_POLY1305: u16 = 0x1303;
pub const AES_128_GCM: u16 = 0x1301;
pub const ECDHE_ECDSA_AES_128_GCM: u16 = 0xc02b;
pub const ECDHE_RSA_AES_128_GCM: u16 = 0xc02f;
pub const ECDHE_RSA_CHACHA20_POLY1305: u16 = 0xcca8;
pub const ECDHE_ECDSA_CHACHA20_POLY1305: u16 = 0xcca9;
const X25519: u16 = 0x001d;
const SECP256R1: u16 = 0x0017;
/// The last 8 bytes of a TLS 1.2 ServerHello's random from a server that also speaks TLS 1.3 (RFC 8446, 4.1.3).
const DOWNGRADE_12: [u8; 8] = [0x44, 0x4f, 0x57, 0x4e, 0x47, 0x52, 0x44, 0x01];

const HELLO_RETRY: [u8; 32] = [
    0xCF, 0x21, 0xAD, 0x74, 0xE5, 0x9A, 0x61, 0x11, 0xBE, 0x1D, 0x8C, 0x02, 0x1E, 0x65, 0xB8, 0x91, 0xC2, 0xA2, 0x11,
    0x16, 0x7A, 0xBB, 0x8C, 0x5E, 0x07, 0x9E, 0x09, 0xE2, 0xC8, 0xA8, 0x33, 0x9C,
];

pub fn random(buffer: &mut [u8]) -> Result<(), String> {
    let mut file = match std::fs::File::open("/dev/urandom") {
        Ok(f) => f,
        Err(e) => return Err(format!("cannot open /dev/urandom: {}", e)),
    };
    match file.read_exact(buffer) {
        Ok(()) => Ok(()),
        Err(e) => Err(format!("cannot read /dev/urandom: {}", e)),
    }
}

/// Reads a handshake or extension structure, failing instead of reading past its end.
struct Cursor<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Cursor<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        if self.p >= self.b.len() {
            return Err(String::from("the server's handshake is cut short"));
        }
        let v = self.b[self.p];
        self.p += 1;
        Ok(v)
    }

    fn u16(&mut self) -> Result<u16, String> {
        let hi = self.u8()? as u16;
        let lo = self.u8()? as u16;
        Ok((hi << 8) | lo)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.b.len() - self.p < n {
            return Err(String::from("the server's handshake is cut short"));
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
}

enum Cipher {
    Chacha([u8; 32]),
    Aes(AesGcm),
}

/// The keys of one direction, and its record number.
struct Keys {
    cipher: Cipher,
    iv: [u8; 12],
    seq: u64,
    /// TLS 1.2: the record's type and length go into the additional data, there is no inner type, and AES-GCM
    /// carries the last 8 bytes of its nonce in each record.
    tls12: bool,
}

impl Keys {
    fn new(suite: u16, secret: &[u8]) -> Keys {
        let iv_bytes = expand_label(secret, b"iv", b"", 12);
        let mut iv = [0u8; 12];
        let mut i = 0;
        while i < 12 {
            iv[i] = iv_bytes[i];
            i += 1;
        }
        let cipher = if suite == CHACHA20_POLY1305 {
            let k = expand_label(secret, b"key", b"", 32);
            let mut key = [0u8; 32];
            let mut i = 0;
            while i < 32 {
                key[i] = k[i];
                i += 1;
            }
            Cipher::Chacha(key)
        } else {
            let k = expand_label(secret, b"key", b"", 16);
            let mut key = [0u8; 16];
            let mut i = 0;
            while i < 16 {
                key[i] = k[i];
                i += 1;
            }
            Cipher::Aes(AesGcm::new(&key))
        };
        Keys { cipher, iv, seq: 0, tls12: false }
    }

    /// TLS 1.2 keys from the key block. For AES-GCM `iv` is the 4-byte salt, and the sequence number fills the rest.
    fn for_tls12(chacha_suite: bool, key: &[u8], salt: &[u8]) -> Keys {
        let mut iv = [0u8; 12];
        let mut i = 0;
        while i < 12 && i < salt.len() {
            iv[i] = salt[i];
            i += 1;
        }
        let cipher = if chacha_suite {
            let mut k = [0u8; 32];
            i = 0;
            while i < 32 && i < key.len() {
                k[i] = key[i];
                i += 1;
            }
            Cipher::Chacha(k)
        } else {
            let mut k = [0u8; 16];
            i = 0;
            while i < 16 && i < key.len() {
                k[i] = key[i];
                i += 1;
            }
            Cipher::Aes(AesGcm::new(&k))
        };
        Keys { cipher, iv, seq: 0, tls12: true }
    }

    /// TLS 1.2's additional data: sequence number, type, version and the plaintext's length (RFC 5246, 6.2.3.3).
    fn aad12(&self, kind: u8, length: usize) -> Vec<u8> {
        let mut aad = self.seq.to_be_bytes().to_vec();
        aad.extend_from_slice(&[kind, 3, 3, ((length >> 8) & 0xff) as u8, (length & 0xff) as u8]);
        aad
    }

    fn seal12(&mut self, kind: u8, plaintext: &[u8]) -> Vec<u8> {
        let aad = self.aad12(kind, plaintext.len());
        let nonce = self.nonce();
        let explicit = self.seq.to_be_bytes();
        self.seq = self.seq.wrapping_add(1);
        match &self.cipher {
            Cipher::Chacha(key) => chacha::seal(key, &nonce, &aad, plaintext),
            Cipher::Aes(gcm) => {
                let mut out = explicit.to_vec();
                out.extend_from_slice(&gcm.seal(&nonce, &aad, plaintext));
                out
            }
        }
    }

    fn open12(&mut self, kind: u8, body: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = self.nonce();
        let mut sealed = body;
        let gcm_suite = match &self.cipher {
            Cipher::Chacha(_) => false,
            Cipher::Aes(_) => true,
        };
        if gcm_suite {
            if body.len() < 8 {
                return None;
            }
            let mut i = 0;
            while i < 8 {
                nonce[4 + i] = body[i];
                i += 1;
            }
            sealed = &body[8..];
        }
        if sealed.len() < 16 {
            return None;
        }
        let aad = self.aad12(kind, sealed.len() - 16);
        self.seq = self.seq.wrapping_add(1);
        match &self.cipher {
            Cipher::Chacha(key) => chacha::open(key, &nonce, &aad, sealed),
            Cipher::Aes(gcm) => gcm.open(&nonce, &aad, sealed),
        }
    }

    fn nonce(&self) -> [u8; 12] {
        let mut n = self.iv;
        let s = self.seq.to_be_bytes();
        let mut i = 0;
        while i < 8 {
            n[4 + i] ^= s[i];
            i += 1;
        }
        n
    }

    fn seal(&mut self, aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let nonce = self.nonce();
        self.seq = self.seq.wrapping_add(1);
        match &self.cipher {
            Cipher::Chacha(key) => chacha::seal(key, &nonce, aad, plaintext),
            Cipher::Aes(gcm) => gcm.seal(&nonce, aad, plaintext),
        }
    }

    fn open(&mut self, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let nonce = self.nonce();
        self.seq = self.seq.wrapping_add(1);
        match &self.cipher {
            Cipher::Chacha(key) => chacha::open(key, &nonce, aad, sealed),
            Cipher::Aes(gcm) => gcm.open(&nonce, aad, sealed),
        }
    }
}

/// What a failed read says. A read that timed out comes back as EAGAIN (11) or ETIMEDOUT (110).
pub fn read_error(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(11) | Some(110) => String::from("the server stopped sending: nothing came before the read timeout"),
        _ => format!("reading from the server failed: {}", e),
    }
}

fn alert_name(code: u8) -> &'static str {
    match code {
        0 => "close_notify",
        10 => "unexpected_message",
        20 => "bad_record_mac",
        40 => "handshake_failure",
        42 => "bad_certificate",
        47 => "illegal_parameter",
        50 => "decode_error",
        51 => "decrypt_error",
        70 => "protocol_version",
        71 => "insufficient_security",
        80 => "internal_error",
        109 => "missing_extension",
        110 => "unsupported_extension",
        112 => "unrecognized_name",
        116 => "certificate_required",
        120 => "no_application_protocol",
        _ => "other",
    }
}

fn alert(data: &[u8]) -> String {
    let code = if data.len() >= 2 { data[1] } else { 255 };
    format!("the server ended the connection: TLS alert {} ({})", code, alert_name(code))
}

pub struct Tls {
    tcp: TcpStream,
    buffer: Vec<u8>,
    pos: usize,
    read_keys: Option<Keys>,
    write_keys: Option<Keys>,
    /// TLS 1.2: the server's keys, which take effect at its ChangeCipherSpec.
    pending_read: Option<Keys>,
    pub suite: u16,
    pub version: u16,
    pub group: u16,
}

impl Tls {
    /// Makes sure `need` unread bytes are buffered; `false` if the connection ended first.
    fn fill(&mut self, need: usize) -> Result<bool, String> {
        while self.buffer.len() - self.pos < need {
            if self.pos > 65536 {
                self.buffer = self.buffer[self.pos..].to_vec();
                self.pos = 0;
            }
            let mut chunk = [0u8; 16384];
            let n = match self.tcp.read(&mut chunk) {
                Ok(n) => n,
                Err(e) => return Err(read_error(&e)),
            };
            if n == 0 {
                return Ok(false);
            }
            self.buffer.extend_from_slice(&chunk[..n]);
        }
        Ok(true)
    }

    /// The next record as it came: its type, header and body.
    fn record(&mut self) -> Result<Option<(u8, [u8; 5], Vec<u8>)>, String> {
        if !self.fill(5)? {
            return Ok(None);
        }
        let p = self.pos;
        let header = [self.buffer[p], self.buffer[p + 1], self.buffer[p + 2], self.buffer[p + 3], self.buffer[p + 4]];
        let length = ((header[3] as usize) << 8) | (header[4] as usize);
        if length > 16384 + 256 {
            return Err(String::from("the server sent a record that is too long"));
        }
        if !self.fill(5 + length)? {
            return Err(String::from("the connection ended in the middle of a record"));
        }
        // Filling may have moved the unread bytes to the front of the buffer.
        let p = self.pos;
        let body = self.buffer[p + 5..p + 5 + length].to_vec();
        self.pos = p + 5 + length;
        if self.pos == self.buffer.len() {
            self.buffer.clear();
            self.pos = 0;
        }
        Ok(Some((header[0], header, body)))
    }

    /// The next record's content type and plaintext, decrypted once there are keys.
    fn next(&mut self) -> Result<Option<(u8, Vec<u8>)>, String> {
        loop {
            let (kind, header, body) = match self.record()? {
                Some(r) => r,
                None => return Ok(None),
            };
            if kind == 20 {
                // ChangeCipherSpec: in TLS 1.2 the server's next records are encrypted; TLS 1.3 sends it only for
                // middleboxes.
                if self.pending_read.is_some() {
                    self.read_keys = self.pending_read.take();
                }
                continue;
            }
            let keys = match &mut self.read_keys {
                Some(k) => k,
                None => return Ok(Some((kind, body))),
            };
            if keys.tls12 {
                if kind != 21 && kind != 22 && kind != 23 {
                    return Err(format!("the server sent an unexpected record of type {}", kind));
                }
                return match keys.open12(kind, &body) {
                    Some(plain) => Ok(Some((kind, plain))),
                    None => Err(String::from("a record from the server failed its integrity check")),
                };
            }
            if kind == 21 {
                return Ok(Some((kind, body)));
            }
            if kind != 23 {
                return Err(format!("the server sent an unexpected record of type {}", kind));
            }
            let mut plain = match keys.open(&header, &body) {
                Some(p) => p,
                None => return Err(String::from("a record from the server failed its integrity check")),
            };
            while plain.last() == Some(&0) {
                plain.pop();
            }
            let inner = match plain.pop() {
                Some(t) => t,
                None => return Err(String::from("the server sent an empty record")),
            };
            return Ok(Some((inner, plain)));
        }
    }

    fn send(&mut self, kind: u8, data: &[u8]) -> Result<(), String> {
        let mut off = 0;
        loop {
            let n = if data.len() - off > 16384 { 16384 } else { data.len() - off };
            let chunk = &data[off..off + n];
            let mut record = Vec::new();
            match &mut self.write_keys {
                None => {
                    // 3.1 for the ClientHello, as RFC 8446 (5.1) advises; 3.3 once a version is agreed.
                    let minor = if self.version == 0 { 1 } else { 3 };
                    record.extend_from_slice(&[kind, 3, minor, (n >> 8) as u8, (n & 0xff) as u8]);
                    record.extend_from_slice(chunk);
                }
                Some(keys) if keys.tls12 => {
                    let sealed = keys.seal12(kind, chunk);
                    let length = sealed.len();
                    record.extend_from_slice(&[kind, 3, 3, ((length >> 8) & 0xff) as u8, (length & 0xff) as u8]);
                    record.extend_from_slice(&sealed);
                }
                Some(keys) => {
                    let mut inner = chunk.to_vec();
                    inner.push(kind);
                    let length = inner.len() + 16;
                    let header = [23u8, 3, 3, (length >> 8) as u8, (length & 0xff) as u8];
                    record.extend_from_slice(&header);
                    let sealed = keys.seal(&header, &inner);
                    record.extend_from_slice(&sealed);
                }
            }
            if let Err(e) = self.tcp.write_all(&record) {
                return Err(format!("writing to the server failed: {}", e));
            }
            off += n;
            if off >= data.len() {
                return Ok(());
            }
        }
    }

    /// "TLS 1.3, X25519, AES-128-GCM" and the like.
    pub fn describe(&self) -> String {
        let version = if self.version == 0x0303 { "TLS 1.2" } else { "TLS 1.3" };
        let group = if self.group == SECP256R1 { "P-256" } else { "X25519" };
        let chacha_suite = self.suite == CHACHA20_POLY1305
            || self.suite == ECDHE_RSA_CHACHA20_POLY1305
            || self.suite == ECDHE_ECDSA_CHACHA20_POLY1305;
        let cipher = if chacha_suite { "ChaCha20-Poly1305" } else { "AES-128-GCM" };
        format!("{}, {}, {}", version, group, cipher)
    }

    pub fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        self.send(23, data)
    }

    /// Everything the server sends until it closes the connection.
    pub fn read_to_end(&mut self, out: &mut Vec<u8>) -> Result<(), String> {
        loop {
            match self.next()? {
                None => return Ok(()),
                Some((23, data)) => out.extend_from_slice(&data),
                // A session ticket or another message after the handshake.
                Some((22, _)) => {}
                Some((21, data)) => {
                    if data.len() >= 2 && data[1] == 0 {
                        return Ok(());
                    }
                    return Err(alert(&data));
                }
                Some((kind, _)) => return Err(format!("the server sent an unexpected record of type {}", kind)),
            }
        }
    }
}

/// The first complete handshake message in `pending`, removed from it.
fn take_message(pending: &mut Vec<u8>) -> Result<Option<Vec<u8>>, String> {
    if pending.len() < 4 {
        return Ok(None);
    }
    let length = ((pending[1] as usize) << 16) | ((pending[2] as usize) << 8) | (pending[3] as usize);
    if length > 1 << 20 {
        return Err(String::from("the server sent a handshake message that is too long"));
    }
    if pending.len() < 4 + length {
        return Ok(None);
    }
    let message = pending[..4 + length].to_vec();
    let rest = pending[4 + length..].to_vec();
    *pending = rest;
    Ok(Some(message))
}

fn push_u16(b: &mut Vec<u8>, v: usize) {
    b.push(((v >> 8) & 0xff) as u8);
    b.push((v & 0xff) as u8);
}

fn extension(b: &mut Vec<u8>, kind: u16, data: &[u8]) {
    push_u16(b, kind as usize);
    push_u16(b, data.len());
    b.extend_from_slice(data);
}

/// The ClientHello: TLS 1.3 and 1.2, a key share for `group`, and the cookie of a HelloRetryRequest if there was one.
fn client_hello(host: &str, client_random: &[u8], session_id: &[u8], group: u16, share: &[u8], cookie: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&[3, 3]);
    body.extend_from_slice(client_random);
    body.push(32);
    body.extend_from_slice(session_id);
    body.extend_from_slice(&[0, 12, 0x13, 0x03, 0x13, 0x01, 0xcc, 0xa9, 0xcc, 0xa8, 0xc0, 0x2b, 0xc0, 0x2f]);
    body.extend_from_slice(&[1, 0]);

    let mut ext = Vec::new();
    let name = host.as_bytes();
    let mut sni = Vec::new();
    push_u16(&mut sni, name.len() + 3);
    sni.push(0);
    push_u16(&mut sni, name.len());
    sni.extend_from_slice(name);
    extension(&mut ext, 0x0000, &sni);
    extension(&mut ext, 0x000a, &[0, 4, 0x00, 0x1d, 0x00, 0x17]);
    // For TLS 1.2: uncompressed points, the extended master secret, and no renegotiation (RFC 8422, 7627, 5746).
    extension(&mut ext, 0x000b, &[1, 0]);
    extension(&mut ext, 0x0017, &[]);
    extension(&mut ext, 0xff01, &[0]);
    extension(
        &mut ext,
        0x000d,
        &[0, 16, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08, 0x05, 0x05, 0x01, 0x08, 0x06, 0x06, 0x01],
    );
    extension(&mut ext, 0x0010, &[0, 9, 8, b'h', b't', b't', b'p', b'/', b'1', b'.', b'1']);
    extension(&mut ext, 0x002b, &[4, 3, 4, 3, 3]);
    let mut shares = Vec::new();
    push_u16(&mut shares, share.len() + 4);
    push_u16(&mut shares, group as usize);
    push_u16(&mut shares, share.len());
    shares.extend_from_slice(share);
    extension(&mut ext, 0x0033, &shares);
    if !cookie.is_empty() {
        extension(&mut ext, 0x002c, cookie);
    }

    push_u16(&mut body, ext.len());
    body.extend_from_slice(&ext);

    let mut message = vec![1u8, ((body.len() >> 16) & 0xff) as u8, ((body.len() >> 8) & 0xff) as u8, (body.len() & 0xff) as u8];
    message.extend_from_slice(&body);
    message
}

/// What a ServerHello or a HelloRetryRequest says.
struct Hello {
    random: [u8; 32],
    retry: bool,
    version: u16,
    suite: u16,
    group: u16,
    key: Vec<u8>,
    cookie: Vec<u8>,
    extended_master: bool,
}

fn server_hello(message: &[u8]) -> Result<Hello, String> {
    let mut c = Cursor { b: message, p: 4 };
    let legacy_version = c.u16()?;
    let r = c.take(32)?;
    let mut random = [0u8; 32];
    let mut retry = true;
    let mut i = 0;
    while i < 32 {
        random[i] = r[i];
        if r[i] != HELLO_RETRY[i] {
            retry = false;
        }
        i += 1;
    }
    let id_length = c.u8()? as usize;
    c.take(id_length)?;
    let suite = c.u16()?;
    c.u8()?;
    let mut h = Hello {
        random,
        retry,
        version: legacy_version,
        suite,
        group: 0,
        key: Vec::new(),
        cookie: Vec::new(),
        extended_master: false,
    };
    // A TLS 1.2 ServerHello may have no extensions at all.
    if c.p == message.len() {
        return Ok(h);
    }
    let ext_length = c.u16()? as usize;
    let ext = c.take(ext_length)?;
    let mut e = Cursor { b: ext, p: 0 };
    while e.p < ext.len() {
        let kind = e.u16()?;
        let length = e.u16()? as usize;
        let data = e.take(length)?;
        let mut d = Cursor { b: data, p: 0 };
        if kind == 0x002b {
            h.version = d.u16()?;
        } else if kind == 0x0033 {
            h.group = d.u16()?;
            // A HelloRetryRequest names only the group.
            if !retry {
                let n = d.u16()? as usize;
                h.key = d.take(n)?.to_vec();
            }
        } else if kind == 0x002c {
            h.cookie = data.to_vec();
        } else if kind == 0x0017 {
            h.extended_master = true;
        } else if kind == 0xff01 && (data.len() != 1 || data[0] != 0) {
            return Err(String::from("the server answered as if renegotiating a connection that is new"));
        }
    }
    Ok(h)
}

/// The next handshake message, reading records as needed.
fn message(t: &mut Tls, pending: &mut Vec<u8>) -> Result<Vec<u8>, String> {
    loop {
        if let Some(m) = take_message(pending)? {
            return Ok(m);
        }
        match t.next()? {
            Some((22, data)) => pending.extend_from_slice(&data),
            Some((21, data)) => return Err(alert(&data)),
            Some((kind, _)) => return Err(format!("the server sent an unexpected record of type {}", kind)),
            None => return Err(String::from("the server closed the connection during the handshake")),
        }
    }
}

/// A new P-256 secret: 32 random bytes, drawn again in the rare case that they are 0 or not below the order.
fn p256_secret() -> Result<[u8; 32], String> {
    loop {
        let mut s = [0u8; 32];
        random(&mut s)?;
        if p256::valid_secret(&s) {
            return Ok(s);
        }
    }
}

/// The shared secret with the server's key `theirs` in `group`.
fn agree(group: u16, theirs: &[u8], x_secret: &[u8; 32], p_secret: &Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    if group == X25519 && theirs.len() == 32 {
        let mut k = [0u8; 32];
        let mut i = 0;
        while i < 32 {
            k[i] = theirs[i];
            i += 1;
        }
        let shared = x25519(x_secret, &k);
        let mut zero = 0u8;
        i = 0;
        while i < 32 {
            zero |= shared[i];
            i += 1;
        }
        if zero == 0 {
            return Err(String::from("the server's key share is not valid"));
        }
        return Ok(shared.to_vec());
    }
    if group == SECP256R1 {
        if let Some(s) = p_secret {
            return match p256::shared(s, theirs) {
                Some(shared) => Ok(shared.to_vec()),
                None => Err(String::from("the server's P-256 key is not a point of the curve")),
            };
        }
    }
    Err(format!("the server chose key exchange group {:#06x}, which was not offered", group))
}

fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    let mut i = 0;
    while i < a.len() {
        diff |= a[i] ^ b[i];
        i += 1;
    }
    diff == 0
}

/// Connects to `host` and runs the handshake.
pub fn connect(host: &str, tcp: TcpStream) -> Result<Tls, String> {
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(20)));
    let mut seed = [0u8; 96];
    random(&mut seed)?;
    let mut secret = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        secret[i] = seed[64 + i];
        i += 1;
    }
    let public = public_key(&secret);
    let hello = client_hello(host, &seed[..32], &seed[32..64], X25519, &public, &[]);

    let mut t = Tls {
        tcp,
        buffer: Vec::new(),
        pos: 0,
        read_keys: None,
        write_keys: None,
        pending_read: None,
        suite: 0,
        version: 0,
        group: 0,
    };
    t.send(22, &hello)?;
    let mut transcript = hello;

    let mut pending: Vec<u8> = Vec::new();
    let mut hello_back = message(&mut t, &mut pending)?;
    if hello_back[0] != 2 {
        return Err(String::from("the server did not answer with a ServerHello"));
    }
    let mut h = server_hello(&hello_back)?;
    let mut p_secret: Option<[u8; 32]> = None;
    if h.retry {
        // A HelloRetryRequest (RFC 8446, 4.1.4): the server wants a key share in another group.
        if h.group != SECP256R1 {
            return Err(format!("the server asked for key exchange group {:#06x}, which lector does not have", h.group));
        }
        let s = p256_secret()?;
        let again = client_hello(host, &seed[..32], &seed[32..64], SECP256R1, &p256::public_key(&s), &h.cookie);
        p_secret = Some(s);
        // The first ClientHello is replaced in the transcript by a message_hash holding its hash (4.4.1).
        let mut replaced = vec![254u8, 0, 0, 32];
        replaced.extend_from_slice(&sha256(&transcript));
        replaced.extend_from_slice(&hello_back);
        replaced.extend_from_slice(&again);
        transcript = replaced;
        t.send(22, &again)?;
        hello_back = message(&mut t, &mut pending)?;
        if hello_back[0] != 2 {
            return Err(String::from("the server did not answer with a ServerHello"));
        }
        h = server_hello(&hello_back)?;
        if h.retry {
            return Err(String::from("the server asked twice to retry the handshake"));
        }
    }
    transcript.extend_from_slice(&hello_back);
    if h.version == 0x0303 {
        return finish_tls12(t, &seed[..32], &h, &secret, p_secret, transcript, pending);
    }
    if h.version != 0x0304 {
        return Err(String::from("the server speaks neither TLS 1.3 nor TLS 1.2"));
    }
    if h.suite != CHACHA20_POLY1305 && h.suite != AES_128_GCM {
        return Err(format!("the server chose cipher suite {:#06x}, which was not offered", h.suite));
    }
    if !pending.is_empty() {
        return Err(String::from("the server sent unencrypted handshake data after its ServerHello"));
    }
    let suite = h.suite;
    t.suite = suite;
    t.version = 0x0304;
    t.group = h.group;
    let shared = agree(h.group, &h.key, &secret, &p_secret)?;

    let zeros = [0u8; 32];
    let empty = sha256(b"");
    let early = hkdf_extract(&zeros, &zeros);
    let derived = expand_label(&early, b"derived", &empty, 32);
    let handshake = hkdf_extract(&derived, &shared);
    let hello_hash = sha256(&transcript);
    let client_hs = expand_label(&handshake, b"c hs traffic", &hello_hash, 32);
    let server_hs = expand_label(&handshake, b"s hs traffic", &hello_hash, 32);
    t.read_keys = Some(Keys::new(suite, &server_hs));

    // EncryptedExtensions, Certificate, CertificateVerify, then the server's Finished.
    loop {
        let mut finished = false;
        while let Some(m) = take_message(&mut pending)? {
            if m[0] == 20 {
                let key = expand_label(&server_hs, b"finished", b"", 32);
                let expected = hmac(&key, &sha256(&transcript));
                if !same(&m[4..], &expected) {
                    return Err(String::from("the server's Finished message does not match the handshake"));
                }
                transcript.extend_from_slice(&m);
                finished = true;
                break;
            }
            if m[0] == 13 {
                return Err(String::from("the server asks for a client certificate (not supported)"));
            }
            transcript.extend_from_slice(&m);
        }
        if finished {
            break;
        }
        match t.next()? {
            Some((22, data)) => pending.extend_from_slice(&data),
            Some((21, data)) => return Err(alert(&data)),
            Some((kind, _)) => return Err(format!("the server sent an unexpected record of type {}", kind)),
            None => return Err(String::from("the server closed the connection during the handshake")),
        }
    }

    let handshake_hash = sha256(&transcript);
    let derived = expand_label(&handshake, b"derived", &empty, 32);
    let master = hkdf_extract(&derived, &zeros);
    let client_app = expand_label(&master, b"c ap traffic", &handshake_hash, 32);
    let server_app = expand_label(&master, b"s ap traffic", &handshake_hash, 32);

    if let Err(e) = t.tcp.write_all(&[20, 3, 3, 0, 1, 1]) {
        return Err(format!("writing to the server failed: {}", e));
    }
    t.write_keys = Some(Keys::new(suite, &client_hs));
    let key = expand_label(&client_hs, b"finished", b"", 32);
    let verify = hmac(&key, &handshake_hash);
    let mut finished = vec![20u8, 0, 0, 32];
    finished.extend_from_slice(&verify);
    t.send(22, &finished)?;

    t.read_keys = Some(Keys::new(suite, &server_app));
    t.write_keys = Some(Keys::new(suite, &client_app));
    Ok(t)
}

/// The rest of a TLS 1.2 handshake, after the ServerHello: the server's certificate and key, our key, then each
/// side's ChangeCipherSpec and Finished (RFC 5246, 7.3; RFC 8422).
fn finish_tls12(
    mut t: Tls,
    client_random: &[u8],
    h: &Hello,
    secret: &[u8; 32],
    p_secret: Option<[u8; 32]>,
    mut transcript: Vec<u8>,
    mut pending: Vec<u8>,
) -> Result<Tls, String> {
    let mut marked = true;
    let mut i = 0;
    while i < 8 {
        if h.random[24 + i] != DOWNGRADE_12[i] {
            marked = false;
        }
        i += 1;
    }
    if marked {
        return Err(String::from(
            "the server answered with TLS 1.2 but marked the answer as a downgrade from TLS 1.3: someone on the path may be tampering with the connection",
        ));
    }
    let chacha_suite = h.suite == ECDHE_RSA_CHACHA20_POLY1305 || h.suite == ECDHE_ECDSA_CHACHA20_POLY1305;
    if !chacha_suite && h.suite != ECDHE_RSA_AES_128_GCM && h.suite != ECDHE_ECDSA_AES_128_GCM {
        return Err(format!("the server chose cipher suite {:#06x}, which was not offered", h.suite));
    }
    t.suite = h.suite;
    t.version = 0x0303;

    // Certificate, ServerKeyExchange, maybe CertificateStatus, then ServerHelloDone.
    let mut server_key: Option<(u16, Vec<u8>)> = None;
    loop {
        let m = message(&mut t, &mut pending)?;
        transcript.extend_from_slice(&m);
        if m[0] == 12 {
            let mut c = Cursor { b: &m, p: 4 };
            if c.u8()? != 3 {
                return Err(String::from("the server's key exchange does not name a curve"));
            }
            let group = c.u16()?;
            let n = c.u8()? as usize;
            server_key = Some((group, c.take(n)?.to_vec()));
            // The server's signature over its key follows. It is not checked, like the certificate (see the top).
        } else if m[0] == 13 {
            return Err(String::from("the server asks for a client certificate (not supported)"));
        } else if m[0] == 14 {
            break;
        }
    }
    let (group, theirs) = match server_key {
        Some(k) => k,
        None => return Err(String::from("the server sent no ECDHE key: lector speaks TLS 1.2 only with ECDHE")),
    };
    let mut p_secret = p_secret;
    let ours = if group == SECP256R1 {
        let s = match p_secret {
            Some(s) => s,
            None => p256_secret()?,
        };
        p_secret = Some(s);
        p256::public_key(&s).to_vec()
    } else {
        public_key(secret).to_vec()
    };
    let shared = agree(group, &theirs, secret, &p_secret)?;
    t.group = group;

    let mut key_exchange = vec![16u8, 0, 0, ((ours.len() + 1) & 0xff) as u8, (ours.len() & 0xff) as u8];
    key_exchange.extend_from_slice(&ours);
    transcript.extend_from_slice(&key_exchange);
    t.send(22, &key_exchange)?;

    let master = if h.extended_master {
        prf(&shared, b"extended master secret", &sha256(&transcript), 48)
    } else {
        let mut randoms = client_random.to_vec();
        randoms.extend_from_slice(&h.random);
        prf(&shared, b"master secret", &randoms, 48)
    };
    let mut seed = h.random.to_vec();
    seed.extend_from_slice(client_random);
    let (k, v) = if chacha_suite { (32, 12) } else { (16, 4) };
    let block = prf(&master, b"key expansion", &seed, 2 * k + 2 * v);
    // client key, server key, client IV, server IV (RFC 5246, 6.3; AEAD suites have no MAC keys).
    let client_keys = Keys::for_tls12(chacha_suite, &block[..k], &block[2 * k..2 * k + v]);
    let server_keys = Keys::for_tls12(chacha_suite, &block[k..2 * k], &block[2 * k + v..2 * k + 2 * v]);

    if let Err(e) = t.tcp.write_all(&[20, 3, 3, 0, 1, 1]) {
        return Err(format!("writing to the server failed: {}", e));
    }
    t.write_keys = Some(client_keys);
    let mut finished = vec![20u8, 0, 0, 12];
    finished.extend_from_slice(&prf(&master, b"client finished", &sha256(&transcript), 12));
    transcript.extend_from_slice(&finished);
    t.send(22, &finished)?;

    t.pending_read = Some(server_keys);
    let m = message(&mut t, &mut pending)?;
    if m[0] != 20 || t.read_keys.is_none() {
        return Err(String::from("the server did not finish the handshake"));
    }
    let expected = prf(&master, b"server finished", &sha256(&transcript), 12);
    if !same(&m[4..], &expected) {
        return Err(String::from("the server's Finished message does not match the handshake"));
    }
    Ok(t)
}
