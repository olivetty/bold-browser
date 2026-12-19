// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! A TLS 1.3 client (RFC 8446): X25519, then TLS_CHACHA20_POLY1305_SHA256 or TLS_AES_128_GCM_SHA256.
//!
//! **The server's certificate is not checked yet.** The connection is encrypted and its handshake is checked
//! (the server's Finished message must match), but nothing proves that the server is the site it claims to be, so
//! someone on the path could stand in for it. Checking the certificate chain is the next step (README.md).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::aes::AesGcm;
use crate::chacha;
use crate::sha256::{expand_label, hkdf_extract, hmac, sha256};
use crate::x25519::{public_key, x25519};

pub const CHACHA20_POLY1305: u16 = 0x1303;
pub const AES_128_GCM: u16 = 0x1301;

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
        Keys { cipher, iv, seq: 0 }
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
    pub suite: u16,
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
                Err(e) => return Err(format!("reading from the server failed: {}", e)),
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
                // change_cipher_spec, sent only for middleboxes.
                continue;
            }
            let keys = match &mut self.read_keys {
                Some(k) => k,
                None => return Ok(Some((kind, body))),
            };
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
                    record.extend_from_slice(&[kind, 3, 1, (n >> 8) as u8, (n & 0xff) as u8]);
                    record.extend_from_slice(chunk);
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

fn client_hello(host: &str, client_random: &[u8], session_id: &[u8], public: &[u8; 32]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&[3, 3]);
    body.extend_from_slice(client_random);
    body.push(32);
    body.extend_from_slice(session_id);
    body.extend_from_slice(&[0, 4, 0x13, 0x03, 0x13, 0x01]);
    body.extend_from_slice(&[1, 0]);

    let mut ext = Vec::new();
    let name = host.as_bytes();
    let mut sni = Vec::new();
    push_u16(&mut sni, name.len() + 3);
    sni.push(0);
    push_u16(&mut sni, name.len());
    sni.extend_from_slice(name);
    extension(&mut ext, 0x0000, &sni);
    extension(&mut ext, 0x000a, &[0, 2, 0x00, 0x1d]);
    extension(
        &mut ext,
        0x000d,
        &[0, 16, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08, 0x05, 0x05, 0x01, 0x08, 0x06, 0x06, 0x01],
    );
    extension(&mut ext, 0x0010, &[0, 9, 8, b'h', b't', b't', b'p', b'/', b'1', b'.', b'1']);
    extension(&mut ext, 0x002b, &[2, 3, 4]);
    let mut share = vec![0u8, 36, 0x00, 0x1d, 0, 32];
    share.extend_from_slice(public);
    extension(&mut ext, 0x0033, &share);

    push_u16(&mut body, ext.len());
    body.extend_from_slice(&ext);

    let mut message = vec![1u8, ((body.len() >> 16) & 0xff) as u8, ((body.len() >> 8) & 0xff) as u8, (body.len() & 0xff) as u8];
    message.extend_from_slice(&body);
    message
}

/// The cipher suite and the server's X25519 key.
fn server_hello(message: &[u8]) -> Result<(u16, [u8; 32]), String> {
    let mut c = Cursor { b: message, p: 4 };
    c.u16()?;
    let server_random = c.take(32)?;
    let mut retry = true;
    let mut i = 0;
    while i < 32 {
        if server_random[i] != HELLO_RETRY[i] {
            retry = false;
        }
        i += 1;
    }
    if retry {
        return Err(String::from("the server asked to retry the handshake with other parameters (not supported yet)"));
    }
    let id_length = c.u8()? as usize;
    c.take(id_length)?;
    let suite = c.u16()?;
    c.u8()?;
    let ext_length = c.u16()? as usize;
    let ext = c.take(ext_length)?;
    let mut e = Cursor { b: ext, p: 0 };
    let mut version = 0u16;
    let mut key: Option<[u8; 32]> = None;
    while e.p < ext.len() {
        let kind = e.u16()?;
        let length = e.u16()? as usize;
        let data = e.take(length)?;
        let mut d = Cursor { b: data, p: 0 };
        if kind == 0x002b {
            version = d.u16()?;
        } else if kind == 0x0033 {
            let group = d.u16()?;
            let n = d.u16()? as usize;
            let k = d.take(n)?;
            if group != 0x001d || n != 32 {
                return Err(String::from("the server chose a key exchange other than X25519"));
            }
            let mut a = [0u8; 32];
            let mut j = 0;
            while j < 32 {
                a[j] = k[j];
                j += 1;
            }
            key = Some(a);
        }
    }
    if version != 0x0304 {
        return Err(String::from("the server does not speak TLS 1.3"));
    }
    if suite != CHACHA20_POLY1305 && suite != AES_128_GCM {
        return Err(format!("the server chose cipher suite {}, which was not offered", suite));
    }
    match key {
        Some(k) => Ok((suite, k)),
        None => Err(String::from("the server sent no key share")),
    }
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
    let hello = client_hello(host, &seed[..32], &seed[32..64], &public);

    let mut t = Tls { tcp, buffer: Vec::new(), pos: 0, read_keys: None, write_keys: None, suite: 0 };
    t.send(22, &hello)?;
    let mut transcript = hello;

    let mut pending: Vec<u8> = Vec::new();
    let hello_back = loop {
        if let Some(m) = take_message(&mut pending)? {
            break m;
        }
        match t.next()? {
            Some((22, data)) => pending.extend_from_slice(&data),
            Some((21, data)) => return Err(alert(&data)),
            Some((kind, _)) => return Err(format!("the server sent an unexpected record of type {}", kind)),
            None => return Err(String::from("the server closed the connection during the handshake")),
        }
    };
    if hello_back[0] != 2 {
        return Err(String::from("the server did not answer with a ServerHello"));
    }
    if !pending.is_empty() {
        return Err(String::from("the server sent unencrypted handshake data after its ServerHello"));
    }
    let (suite, server_key) = server_hello(&hello_back)?;
    transcript.extend_from_slice(&hello_back);
    t.suite = suite;

    let shared = x25519(&secret, &server_key);
    let mut zero = true;
    i = 0;
    while i < 32 {
        if shared[i] != 0 {
            zero = false;
        }
        i += 1;
    }
    if zero {
        return Err(String::from("the server's key share is not valid"));
    }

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
