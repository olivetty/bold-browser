// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! A TLS client. TLS 1.3 (RFC 8446) with X25519MLKEM768 (ML-KEM-768 beside X25519, RFC 10024)
//! or X25519, or P-256 when the server asks for it by a HelloRetryRequest; then TLS_AES_128_GCM_SHA256,
//! TLS_AES_256_GCM_SHA384 or TLS_CHACHA20_POLY1305_SHA256. TLS 1.2 (RFC 5246) for servers that speak nothing newer:
//! ECDHE with X25519 or P-256 (RFC 8422), the extended master secret (RFC 7627), and AES-GCM (RFC 5288) or
//! ChaCha20-Poly1305 (RFC 7905); a TLS 1.2 answer that carries the downgrade mark of RFC 8446, 4.1.3, is refused.
//! TLS 1.2 also takes the RSA key exchange (RFC 5246, 7.4.7.1) with AES-GCM, which Chrome still offers last.
//!
//! The ClientHello is Chrome 159's (docs/CHROME.md): GREASE (RFC 8701), its cipher suites and extensions in a new
//! random order each time, a GREASE Encrypted Client Hello (RFC 9849), Trust Anchor IDs, ALPS and ML-DSA signature
//! schemes, as BoringSSL builds them (ssl/extensions.cc, ssl/encrypted_client_hello.cc, ssl/handshake.cc). It offers
//! the CBC suites Chrome offers; a server that picks one is refused with a clear message, since lector has no CBC.
//!
//! The server must prove who it is: its certificate chain must lead to a root the system trusts and name the host
//! (src/x509.rs, docs/CERTS.md), and it must sign the handshake with that certificate's key: CertificateVerify in
//! TLS 1.3 (RFC 8446 4.4.3), the signature of ServerKeyExchange in TLS 1.2 (RFC 8422 5.4).

use crate::signature::{self, describe, digest, length, Hash, Key, Scheme};
use crate::x509;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::gcm::AesGcm;
use crate::chacha;
use crate::p256;
use crate::rsa;
use crate::brotli;
use crate::kdf::{expand_label, hkdf_extract, hmac, prf};
use crate::x25519::{public_key, x25519};

pub const CHACHA20_POLY1305: u16 = 0x1303;
pub const AES_128_GCM: u16 = 0x1301;
pub const AES_256_GCM: u16 = 0x1302;
pub const ECDHE_ECDSA_AES_256_GCM: u16 = 0xc02c;
pub const ECDHE_RSA_AES_256_GCM: u16 = 0xc030;
/// Offered because Chrome offers them, but not spoken: lector has no AES-CBC. A server that picks one is refused
/// with a clear message; none of the 100 pages of the benchmark did (2026-12-19).
const ECDHE_RSA_AES_128_CBC: u16 = 0xc013;
const ECDHE_RSA_AES_256_CBC: u16 = 0xc014;
const RSA_AES_128_CBC: u16 = 0x002f;
const RSA_AES_256_CBC: u16 = 0x0035;
/// TLS 1.2 with the server's RSA key for the key exchange (RFC 5246 7.4.7.1, RFC 5288): no forward secrecy, offered
/// last as Chrome offers it.
const RSA_AES_128_GCM: u16 = 0x009c;
const RSA_AES_256_GCM: u16 = 0x009d;
/// Offer certificate compression with brotli (RFC 8879), as Chrome does.
const CERTIFICATE_BROTLI: bool = true;
pub const ECDHE_ECDSA_AES_128_GCM: u16 = 0xc02b;
pub const ECDHE_RSA_AES_128_GCM: u16 = 0xc02f;
pub const ECDHE_RSA_CHACHA20_POLY1305: u16 = 0xcca8;
pub const ECDHE_ECDSA_CHACHA20_POLY1305: u16 = 0xcca9;
const X25519: u16 = 0x001d;
/// ML-KEM-768 and X25519 together: the client sends the ML-KEM encapsulation key then its X25519 key (1,216 bytes),
/// the server the ML-KEM ciphertext then its X25519 key (1,120 bytes), and the shared secret is ML-KEM's then
/// X25519's (RFC 10024, 4; it was draft-ietf-tls-ecdhe-mlkem-05).
const X25519MLKEM768: u16 = 0x11ec;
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

    fn u24(&mut self) -> Result<usize, String> {
        let a = self.u8()? as usize;
        let b = self.u8()? as usize;
        let c = self.u8()? as usize;
        Ok((a << 16) | (b << 8) | c)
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

/// The hash a cipher suite names: SHA-384 for the AES-256-GCM suites, SHA-256 for the others.
fn suite_hash(suite: u16) -> Hash {
    if suite == AES_256_GCM || suite == ECDHE_ECDSA_AES_256_GCM || suite == ECDHE_RSA_AES_256_GCM || suite == RSA_AES_256_GCM {
        Hash::Sha384
    } else {
        Hash::Sha256
    }
}

/// The length of a suite's key: 32 bytes for ChaCha20-Poly1305 and AES-256-GCM, 16 for AES-128-GCM.
fn key_length(suite: u16) -> usize {
    if suite == AES_128_GCM || suite == ECDHE_ECDSA_AES_128_GCM || suite == ECDHE_RSA_AES_128_GCM || suite == RSA_AES_128_GCM {
        16
    } else {
        32
    }
}

fn is_chacha(suite: u16) -> bool {
    suite == CHACHA20_POLY1305 || suite == ECDHE_RSA_CHACHA20_POLY1305 || suite == ECDHE_ECDSA_CHACHA20_POLY1305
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
    fn new(suite: u16, secret: &[u8]) -> Result<Keys, String> {
        let hash = suite_hash(suite);
        let iv_bytes = expand_label(hash, secret, b"iv", b"", 12);
        let key = expand_label(hash, secret, b"key", b"", key_length(suite));
        let mut keys = Keys::for_tls12(is_chacha(suite), &key, &iv_bytes)?;
        keys.tls12 = false;
        Ok(keys)
    }

    /// TLS 1.2 keys from the key block. For AES-GCM `iv` is the 4-byte salt, and the sequence number fills the rest.
    fn for_tls12(chacha_suite: bool, key: &[u8], salt: &[u8]) -> Result<Keys, String> {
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
            match AesGcm::new(key) {
                Some(gcm) => Cipher::Aes(gcm),
                None => return Err(String::from("an AES key of a length lector does not know")),
            }
        };
        Ok(Keys { cipher, iv, seq: 0, tls12: true })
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
    /// The kind of the server's key, once its certificate is checked.
    pub key: String,
    /// The time spent checking the certificate chain and the server's signature.
    pub check_ms: f64,
    /// The application protocol the server chose by ALPN: "h2", "http/1.1", or empty if it chose none.
    pub alpn: Vec<u8>,
    /// The server sent its certificate compressed with brotli (RFC 8879).
    pub packed: bool,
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
        let group = if self.group == SECP256R1 {
            "P-256"
        } else if self.group == X25519MLKEM768 {
            "X25519MLKEM768"
        } else {
            "X25519"
        };
        let cipher = if is_chacha(self.suite) {
            "ChaCha20-Poly1305"
        } else if key_length(self.suite) == 32 {
            "AES-256-GCM"
        } else {
            "AES-128-GCM"
        };
        let packed = if self.packed { " (sent with brotli)" } else { "" };
        format!("{}, {}, {}, {} certificate{} checked in {:.1} ms", version, group, cipher, self.key, packed, self.check_ms)
    }

    pub fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        self.send(23, data)
    }

    /// The next piece of application data, or None once the server has closed the connection.
    pub fn read_some(&mut self) -> Result<Option<Vec<u8>>, String> {
        loop {
            match self.next()? {
                None => return Ok(None),
                Some((23, data)) => {
                    if !data.is_empty() {
                        return Ok(Some(data));
                    }
                }
                // A session ticket or another message after the handshake.
                Some((22, _)) => {}
                Some((21, data)) => {
                    if data.len() >= 2 && data[1] == 0 {
                        return Ok(None);
                    }
                    return Err(alert(&data));
                }
                Some((kind, _)) => return Err(format!("the server sent an unexpected record of type {}", kind)),
            }
        }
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
/// The Certificate message that a CompressedCertificate holds (RFC 8879, 4): brotli, the only algorithm lector offers,
/// and exactly the length the server states, which is at most 2^24 - 1 bytes by its encoding.
fn uncompress_certificate(body: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = Cursor { b: body, p: 0 };
    let algorithm = c.u16()?;
    let length = c.u24()?;
    let n = c.u24()?;
    let packed = c.take(n)?;
    if c.p != body.len() || algorithm != 2 || !CERTIFICATE_BROTLI {
        return Err(String::from("the server compressed its certificate in a way that was not offered"));
    }
    let whole = match brotli::decompress(packed, length) {
        Ok(w) => w,
        Err(e) => return Err(format!("the server's compressed certificate cannot be unpacked: {}", e)),
    };
    if whole.len() != length {
        return Err(String::from("the server's compressed certificate unpacks to another length than it says"));
    }
    Ok(whole)
}

/// What the server's EncryptedExtensions says: the protocol chosen by ALPN (empty if none), and whether it sent
/// ALPS settings (application_settings, 17613).
fn encrypted_extensions(body: &[u8]) -> Result<(Vec<u8>, bool), String> {
    let mut c = Cursor { b: body, p: 0 };
    let total = c.u16()? as usize;
    let ext = c.take(total)?;
    if c.p != body.len() {
        return Err(String::from("the server's EncryptedExtensions is not well formed"));
    }
    let mut e = Cursor { b: ext, p: 0 };
    let mut alpn = Vec::new();
    let mut alps = false;
    while e.p < ext.len() {
        let kind = e.u16()?;
        let n = e.u16()? as usize;
        let data = e.take(n)?;
        if kind == 0x0010 {
            alpn = alpn_chosen(data)?;
        } else if kind == 0x44cd {
            alps = true;
        }
    }
    Ok((alpn, alps))
}

/// The protocol an ALPN extension of the server names (RFC 7301, 3.1): a list of exactly one name we offered.
fn alpn_chosen(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = Cursor { b: data, p: 0 };
    let total = c.u16()? as usize;
    let n = c.u8()? as usize;
    let name = c.take(n)?.to_vec();
    if total != n + 1 || c.p != data.len() || !(name == b"h2" || name == b"http/1.1") {
        return Err(String::from("the server chose an application protocol that was not offered"));
    }
    Ok(name)
}

/// Chrome's trust anchor IDs (draft-ietf-tls-trust-anchor-ids-08), as Chrome 159 sent them on 2026-12-19: the
/// list, each ID its relative OID's contents octets with a length byte. tools/upstream.txt follows Chrome's list.
const TRUST_ANCHORS: [u8; 186] = [
    0x00, 0xb8, 0x05, 0x82, 0xdf, 0x13, 0x02, 0x01, 0x05, 0x82, 0xdf, 0x13, 0x02, 0x06, 0x05, 0x82, 0xdf, 0x13,
    0x02, 0x0d, 0x05, 0x82, 0xdf, 0x13, 0x02, 0x0e, 0x05, 0x82, 0xdf, 0x13, 0x02, 0x0f, 0x05, 0x82, 0xdf, 0x13,
    0x02, 0x12, 0x05, 0x82, 0xdf, 0x13, 0x02, 0x13, 0x05, 0x82, 0xdf, 0x13, 0x02, 0x14, 0x08, 0x83, 0x9a, 0x64,
    0x8c, 0x9b, 0x2d, 0x01, 0x07, 0x08, 0x83, 0x9a, 0x64, 0x8c, 0x9b, 0x2d, 0x01, 0x08, 0x08, 0x83, 0x9a, 0x64,
    0x8c, 0x9b, 0x2d, 0x01, 0x09, 0x08, 0x83, 0x9a, 0x64, 0x8c, 0x9b, 0x2d, 0x01, 0x0a, 0x08, 0x83, 0x9a, 0x64,
    0x8c, 0x9b, 0x2d, 0x01, 0x0b, 0x08, 0x83, 0x9a, 0x64, 0x8c, 0x9b, 0x2d, 0x01, 0x0c, 0x08, 0x83, 0x9a, 0x64,
    0x8c, 0x9b, 0x2d, 0x01, 0x0d, 0x08, 0x83, 0x9a, 0x64, 0x8c, 0x9b, 0x2d, 0x01, 0x12, 0x08, 0x83, 0x9a, 0x64,
    0x8c, 0x9b, 0x2d, 0x01, 0x13, 0x04, 0xd6, 0x79, 0x09, 0x01, 0x04, 0xd6, 0x79, 0x09, 0x04, 0x04, 0xd6, 0x79,
    0x09, 0x05, 0x04, 0xd6, 0x79, 0x09, 0x06, 0x04, 0xd6, 0x79, 0x09, 0x07, 0x04, 0xd6, 0x79, 0x09, 0x08, 0x04,
    0xd6, 0x79, 0x09, 0x0a, 0x04, 0xd6, 0x79, 0x09, 0x0b, 0x04, 0xd6, 0x79, 0x09, 0x0c, 0x04, 0xd6, 0x79, 0x09,
    0x0d, 0x04, 0xd6, 0x79, 0x09, 0x0f,
];

/// The extensions of the ClientHello, in BoringSSL's order before Chrome permutes them (ssl/extensions.cc,
/// kExtensions): server_name, encrypted_client_hello, extended_master_secret, renegotiation_info, supported_groups,
/// ec_point_formats, session_ticket, application_layer_protocol_negotiation, status_request, signature_algorithms,
/// signed_certificate_timestamp, application_settings, key_share, psk_key_exchange_modes, cookie,
/// supported_versions, compress_certificate, trust_anchors.
const EXTENSIONS: usize = 18;

/// What stays the same between the two ClientHellos of one handshake (RFC 8446 4.1.2 asks the second to differ only
/// in its key shares and cookie): the GREASE values (RFC 8701), the order of the extensions, the GREASE ECH.
pub struct Fingerprint {
    /// BoringSSL's GREASE indices (ssl/internal.h): cipher, group, extension 1, extension 2, version, ticket,
    /// ECH config ID, signature algorithm.
    grease: [u16; 8],
    order: [usize; EXTENSIONS],
    ech: Vec<u8>,
    /// Offer HTTP/2 by ALPN, with ALPS (Chrome sends ALPS for h2 with empty settings).
    pub h2: bool,
    /// Offer certificate compression with brotli (RFC 8879).
    pub brotli: bool,
}

impl Fingerprint {
    /// A new random one, drawn as BoringSSL draws it for Chrome (GREASE: ssl/handshake.cc; extension order:
    /// ssl_setup_extension_permutation, a Fisher-Yates shuffle; GREASE ECH: setup_ech_grease in
    /// ssl/encrypted_client_hello.cc, with AES-128-GCM as on a processor with AES instructions).
    pub fn new(h2: bool, brotli: bool) -> Result<Fingerprint, String> {
        let mut seed = [0u8; 8 + 4 * EXTENSIONS + 2 + 32];
        random(&mut seed)?;
        let mut grease = [0u16; 8];
        let mut i = 0;
        while i < 8 {
            let v = ((seed[i] & 0xf0) | 0x0a) as u16;
            grease[i] = (v << 8) | v;
            i += 1;
        }
        if grease[3] == grease[2] {
            grease[3] ^= 0x1010;
        }
        let mut order = [0usize; EXTENSIONS];
        i = 0;
        while i < EXTENSIONS {
            order[i] = i;
            i += 1;
        }
        i = EXTENSIONS - 1;
        while i > 0 {
            let r = ((seed[8 + 4 * i] as u32) << 24)
                | ((seed[9 + 4 * i] as u32) << 16)
                | ((seed[10 + 4 * i] as u32) << 8)
                | (seed[11 + 4 * i] as u32);
            let j = (r as usize) % (i + 1);
            let t = order[i];
            order[i] = order[j];
            order[j] = t;
            i -= 1;
        }
        // The payload of a plausible ClientHelloInner: 32 times 4 to 7 bytes, and the AEAD's 16-byte tag.
        let k = 4 + (seed[8 + 4 * EXTENSIONS] % 4) as usize;
        let payload = 32 * k + 16;
        let mut enc_secret = [0u8; 32];
        i = 0;
        while i < 32 {
            enc_secret[i] = seed[10 + 4 * EXTENSIONS + i];
            i += 1;
        }
        // outer, HKDF-SHA256, AES-128-GCM, a random config ID, the 32-byte X25519 enc, the payload.
        let mut ech = vec![0u8, 0x00, 0x01, 0x00, 0x01, seed[6], 0, 32];
        ech.extend_from_slice(&public_key(&enc_secret));
        ech.push(((payload >> 8) & 0xff) as u8);
        ech.push((payload & 0xff) as u8);
        let mut body = vec![0u8; payload];
        random(&mut body)?;
        ech.extend_from_slice(&body);
        Ok(Fingerprint { grease, order, ech, h2, brotli })
    }
}

/// A ClientHello as Chrome 159 sends it (measured on 2026-12-19 with tls.peet.ws: docs/CHROME.md): GREASE,
/// Chrome's cipher suites, extensions and their contents, the extensions in a random order between two GREASE ones.
fn client_hello(
    host: &str,
    client_random: &[u8],
    session_id: &[u8],
    shares: &[(u16, Vec<u8>)],
    cookie: &[u8],
    look: &Fingerprint,
    first: bool,
) -> Vec<u8> {
    let g = &look.grease;
    let mut body = Vec::new();
    body.extend_from_slice(&[3, 3]);
    body.extend_from_slice(client_random);
    body.push(32);
    body.extend_from_slice(session_id);
    let suites: [u16; 16] = [
        g[0],
        AES_128_GCM,
        AES_256_GCM,
        CHACHA20_POLY1305,
        ECDHE_ECDSA_AES_128_GCM,
        ECDHE_RSA_AES_128_GCM,
        ECDHE_ECDSA_AES_256_GCM,
        ECDHE_RSA_AES_256_GCM,
        ECDHE_ECDSA_CHACHA20_POLY1305,
        ECDHE_RSA_CHACHA20_POLY1305,
        ECDHE_RSA_AES_128_CBC,
        ECDHE_RSA_AES_256_CBC,
        RSA_AES_128_GCM,
        RSA_AES_256_GCM,
        RSA_AES_128_CBC,
        RSA_AES_256_CBC,
    ];
    push_u16(&mut body, 2 * suites.len());
    let mut i = 0;
    while i < suites.len() {
        push_u16(&mut body, suites[i] as usize);
        i += 1;
    }
    body.extend_from_slice(&[1, 0]);

    let mut ext = Vec::new();
    extension(&mut ext, g[2], &[]);
    let mut n = 0;
    while n < EXTENSIONS {
        let which = look.order[n];
        n += 1;
        let mut data = Vec::new();
        let kind: u16 = match which {
            0 => {
                let name = host.as_bytes();
                push_u16(&mut data, name.len() + 3);
                data.push(0);
                push_u16(&mut data, name.len());
                data.extend_from_slice(name);
                0x0000
            }
            1 => {
                data.extend_from_slice(&look.ech);
                0xfe0d
            }
            2 => 0x0017,
            3 => {
                data.push(0);
                0xff01
            }
            4 => {
                // In TLS 1.2 the list also names the curves of certificates the client can check (RFC 8422 5.1.1).
                let groups = [g[1], X25519MLKEM768, X25519, SECP256R1, 0x0018];
                push_u16(&mut data, 2 * groups.len());
                let mut k = 0;
                while k < groups.len() {
                    push_u16(&mut data, groups[k] as usize);
                    k += 1;
                }
                0x000a
            }
            5 => {
                data.extend_from_slice(&[1, 0]);
                0x000b
            }
            6 => 0x0023,
            7 => {
                if look.h2 {
                    data.extend_from_slice(&[0, 12, 2, b'h', b'2', 8, b'h', b't', b't', b'p', b'/', b'1', b'.', b'1']);
                } else {
                    data.extend_from_slice(&[0, 9, 8, b'h', b't', b't', b'p', b'/', b'1', b'.', b'1']);
                }
                0x0010
            }
            8 => {
                data.extend_from_slice(&[1, 0, 0, 0, 0]);
                0x0005
            }
            9 => {
                let algorithms = [
                    g[7], 0x0904, 0x0905, 0x0906, 0x0403, 0x0804, 0x0401, 0x0503, 0x0805, 0x0501, 0x0806, 0x0601,
                ];
                push_u16(&mut data, 2 * algorithms.len());
                let mut k = 0;
                while k < algorithms.len() {
                    push_u16(&mut data, algorithms[k] as usize);
                    k += 1;
                }
                0x000d
            }
            10 => 0x0012,
            11 => {
                if !look.h2 {
                    continue;
                }
                data.extend_from_slice(&[0, 3, 2, b'h', b'2']);
                0x44cd
            }
            12 => {
                let mut list = Vec::new();
                if first {
                    // A GREASE key share of one byte, in the first ClientHello only (BoringSSL ssl_setup_key_shares).
                    push_u16(&mut list, g[1] as usize);
                    list.extend_from_slice(&[0, 1, 0]);
                }
                let mut k = 0;
                while k < shares.len() {
                    push_u16(&mut list, shares[k].0 as usize);
                    push_u16(&mut list, shares[k].1.len());
                    list.extend_from_slice(&shares[k].1);
                    k += 1;
                }
                push_u16(&mut data, list.len());
                data.extend_from_slice(&list);
                0x0033
            }
            13 => {
                data.extend_from_slice(&[1, 1]);
                0x002d
            }
            14 => {
                if cookie.is_empty() {
                    continue;
                }
                data.extend_from_slice(cookie);
                0x002c
            }
            15 => {
                data.push(6);
                push_u16(&mut data, g[4] as usize);
                data.extend_from_slice(&[3, 4, 3, 3]);
                0x002b
            }
            16 => {
                if !look.brotli {
                    continue;
                }
                data.extend_from_slice(&[2, 0, 2]);
                0x001b
            }
            _ => {
                data.extend_from_slice(&TRUST_ANCHORS);
                0xca34
            }
        };
        extension(&mut ext, kind, &data);
    }
    extension(&mut ext, g[3], &[0]);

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
    /// TLS 1.2: the protocol chosen by ALPN in the ServerHello.
    alpn: Vec<u8>,
    /// TLS 1.2: the server will send a NewSessionTicket (RFC 5077, 3.2).
    ticket: bool,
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
        alpn: Vec::new(),
        ticket: false,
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
        } else if kind == 0x0010 {
            h.alpn = alpn_chosen(data)?;
        } else if kind == 0x0023 {
            h.ticket = true;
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
/// The client's half of an X25519MLKEM768 exchange: the ML-KEM-768 decapsulation key and an X25519 secret of its own.
struct Hybrid {
    dk: Vec<u8>,
    x_secret: [u8; 32],
}

fn agree(
    group: u16,
    theirs: &[u8],
    x_secret: &[u8; 32],
    p_secret: &Option<[u8; 32]>,
    hybrid: &Option<Hybrid>,
) -> Result<Vec<u8>, String> {
    if group == X25519MLKEM768 {
        let hy = match hybrid {
            Some(h) => h,
            None => return Err(String::from("the server chose X25519MLKEM768 after a retry that did not offer it")),
        };
        if theirs.len() != 1120 {
            return Err(String::from("the server's X25519MLKEM768 key share has the wrong length"));
        }
        let mut shared = match mlkem::decaps(&mlkem::MLKEM768, &hy.dk, &theirs[..1088]) {
            Some(k) => k.to_vec(),
            None => return Err(String::from("the server's ML-KEM ciphertext could not be decapsulated")),
        };
        let x = agree(X25519, &theirs[1088..], &hy.x_secret, &None, &None)?;
        shared.extend_from_slice(&x);
        return Ok(shared);
    }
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
/// The certificates of a Certificate message's list: each a 3-byte length and DER, followed in TLS 1.3 by its
/// extensions (RFC 8446 4.4.2, RFC 5246 7.4.2).
fn certificates(list: &[u8], tls13: bool) -> Result<Vec<Vec<u8>>, String> {
    let bad = || String::from("the server's Certificate message is not well formed");
    let mut out = Vec::new();
    let mut c = Cursor { b: list, p: 0 };
    let total = c.u24().map_err(|_| bad())?;
    if total != list.len() - 3 {
        return Err(bad());
    }
    while c.p < list.len() {
        let n = c.u24().map_err(|_| bad())?;
        out.push(c.take(n).map_err(|_| bad())?.to_vec());
        if tls13 {
            let e = c.u16().map_err(|_| bad())? as usize;
            c.take(e).map_err(|_| bad())?;
        }
    }
    Ok(out)
}

/// The signature scheme a server used (RFC 8446 4.2.3), if lector offered it; TLS 1.3 allows no PKCS#1 v1.5 there.
fn scheme_of(code: u16, tls13: bool) -> Option<Scheme> {
    match code {
        0x0403 => Some(Scheme::Ecdsa(Hash::Sha256)),
        0x0503 => Some(Scheme::Ecdsa(Hash::Sha384)),
        0x0804 => Some(Scheme::Pss(Hash::Sha256)),
        0x0805 => Some(Scheme::Pss(Hash::Sha384)),
        0x0806 => Some(Scheme::Pss(Hash::Sha512)),
        0x0904 if tls13 => Some(Scheme::MlDsa(44)),
        0x0905 if tls13 => Some(Scheme::MlDsa(65)),
        0x0906 if tls13 => Some(Scheme::MlDsa(87)),
        0x0401 if !tls13 => Some(Scheme::Pkcs1(Hash::Sha256)),
        0x0501 if !tls13 => Some(Scheme::Pkcs1(Hash::Sha384)),
        0x0601 if !tls13 => Some(Scheme::Pkcs1(Hash::Sha512)),
        _ => None,
    }
}

/// Checks a signature of the handshake by the server's key: `message` is what was signed, `signed` the scheme, a
/// 2-byte length and the signature.
fn check_signed(key: &Option<Key>, message: &[u8], signed: &[u8], tls13: bool, what: &str) -> Result<(), String> {
    let key = match key {
        Some(k) => k,
        None => return Err(format!("the server sent its {} before its certificate", what)),
    };
    let mut c = Cursor { b: signed, p: 0 };
    let code = c.u16()?;
    let n = c.u16()? as usize;
    let sig = c.take(n)?;
    let scheme = match scheme_of(code, tls13) {
        Some(s) => s,
        None => return Err(format!("the server signed its {} with scheme {:#06x}, which lector did not offer", what, code)),
    };
    // In TLS 1.3 an ECDSA scheme names the curve too.
    let fits = match (key, scheme) {
        (Key::P256(_), Scheme::Ecdsa(h)) => !tls13 || h == Hash::Sha256,
        (Key::P384(_), Scheme::Ecdsa(h)) => !tls13 || h == Hash::Sha384,
        (Key::Rsa(_, _), Scheme::Pkcs1(_)) => true,
        (Key::Rsa(_, _), Scheme::Pss(_)) => true,
        (Key::MlDsa(a, _), Scheme::MlDsa(b)) => *a == b,
        _ => false,
    };
    if !fits || !signature::verify(key, scheme, message, sig) {
        return Err(format!(
            "the server's {} is not signed by the key of its certificate: someone on the path may be standing in for the site",
            what
        ));
    }
    Ok(())
}

/// A TLS connection to `host` that looks like Chrome's; `h2` offers HTTP/2 by ALPN, and `t.alpn` says what the
/// server chose.
pub fn connect(host: &str, tcp: TcpStream, h2: bool) -> Result<Tls, String> {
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
    // X25519MLKEM768 first, then X25519 alone, each with its own X25519 key, as Chrome sends them.
    let mut kem_seed = [0u8; 96];
    random(&mut kem_seed)?;
    let mut d = [0u8; 32];
    let mut z = [0u8; 32];
    let mut hx = [0u8; 32];
    i = 0;
    while i < 32 {
        d[i] = kem_seed[i];
        z[i] = kem_seed[32 + i];
        hx[i] = kem_seed[64 + i];
        i += 1;
    }
    let (ek, dk) = mlkem::keygen(&mlkem::MLKEM768, &d, &z);
    let mut hybrid_share = ek;
    hybrid_share.extend_from_slice(&public_key(&hx));
    let mut hybrid = Some(Hybrid { dk, x_secret: hx });
    let shares = vec![(X25519MLKEM768, hybrid_share), (X25519, public.to_vec())];
    let look = Fingerprint::new(h2, CERTIFICATE_BROTLI)?;
    let hello = client_hello(host, &seed[..32], &seed[32..64], &shares, &[], &look, true);

    let mut t = Tls {
        key: String::new(),
        check_ms: 0.0,
        tcp,
        buffer: Vec::new(),
        pos: 0,
        read_keys: None,
        write_keys: None,
        pending_read: None,
        suite: 0,
        version: 0,
        group: 0,
        alpn: Vec::new(),
        packed: false,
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
        let again = client_hello(
            host,
            &seed[..32],
            &seed[32..64],
            &[(SECP256R1, p256::public_key(&s).to_vec())],
            &h.cookie,
            &look,
            false,
        );
        hybrid = None;
        p_secret = Some(s);
        // The first ClientHello is replaced in the transcript by a message_hash holding its hash (4.4.1).
        let retry_hash = suite_hash(h.suite);
        let mut replaced = vec![254u8, 0, 0, length(retry_hash) as u8];
        replaced.extend_from_slice(&digest(retry_hash, &transcript));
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
        if h.alpn == b"h2" && !h2 {
            return Err(String::from("the server chose HTTP/2, which was not offered"));
        }
        t.alpn = h.alpn.clone();
        return finish_tls12(t, host, &seed[..32], &h, &secret, p_secret, transcript, pending);
    }
    if h.version != 0x0304 {
        return Err(String::from("the server speaks neither TLS 1.3 nor TLS 1.2"));
    }
    if h.suite != CHACHA20_POLY1305 && h.suite != AES_128_GCM && h.suite != AES_256_GCM {
        return Err(format!("the server chose cipher suite {:#06x}, which was not offered", h.suite));
    }
    if !pending.is_empty() {
        return Err(String::from("the server sent unencrypted handshake data after its ServerHello"));
    }
    let suite = h.suite;
    t.suite = suite;
    t.version = 0x0304;
    t.group = h.group;
    let shared = agree(h.group, &h.key, &secret, &p_secret, &hybrid)?;

    let hash = suite_hash(suite);
    let hl = length(hash);
    let zeros = vec![0u8; hl];
    let empty = digest(hash, b"");
    let early = hkdf_extract(hash, &zeros, &zeros);
    let derived = expand_label(hash, &early, b"derived", &empty, hl);
    let handshake = hkdf_extract(hash, &derived, &shared);
    let hello_hash = digest(hash, &transcript);
    let client_hs = expand_label(hash, &handshake, b"c hs traffic", &hello_hash, hl);
    let server_hs = expand_label(hash, &handshake, b"s hs traffic", &hello_hash, hl);
    t.read_keys = Some(Keys::new(suite, &server_hs)?);

    // EncryptedExtensions, Certificate, CertificateVerify, then the server's Finished.
    let mut server_key: Option<Key> = None;
    let mut proved = false;
    let mut alps = false;
    loop {
        let mut finished = false;
        while let Some(m) = take_message(&mut pending)? {
            if m[0] == 8 {
                let (alpn, settings) = encrypted_extensions(&m[4..])?;
                if alpn == b"h2" && !h2 || settings && alpn != b"h2" {
                    return Err(String::from("the server chose an application protocol or settings that were not offered"));
                }
                t.alpn = alpn;
                alps = settings;
            } else if m[0] == 11 || m[0] == 25 {
                // A Certificate, or a CompressedCertificate that holds one (RFC 8879, 4).
                let whole = if m[0] == 25 { uncompress_certificate(&m[4..])? } else { m[4..].to_vec() };
                t.packed = m[0] == 25;
                if whole.is_empty() || 1 + whole[0] as usize > whole.len() {
                    return Err(String::from("the server's Certificate message is not well formed"));
                }
                let started = Instant::now();
                let chain = certificates(&whole[1 + whole[0] as usize..], true)?;
                let key = x509::check_server(&chain, host)?;
                t.check_ms += started.elapsed().as_secs_f64() * 1000.0;
                t.key = describe(&key);
                server_key = Some(key);
            } else if m[0] == 15 {
                let mut content = vec![0x20u8; 64];
                content.extend_from_slice(b"TLS 1.3, server CertificateVerify");
                content.push(0);
                content.extend_from_slice(&digest(hash, &transcript));
                let started = Instant::now();
                check_signed(&server_key, &content, &m[4..], true, "CertificateVerify")?;
                t.check_ms += started.elapsed().as_secs_f64() * 1000.0;
                proved = true;
            }
            if m[0] == 20 {
                if !proved {
                    return Err(String::from("the server finished the handshake without proving who it is (no certificate)"));
                }
                let key = expand_label(hash, &server_hs, b"finished", b"", hl);
                let expected = hmac(hash, &key, &digest(hash, &transcript));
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

    let handshake_hash = digest(hash, &transcript);
    let derived = expand_label(hash, &handshake, b"derived", &empty, hl);
    let master = hkdf_extract(hash, &derived, &zeros);
    let client_app = expand_label(hash, &master, b"c ap traffic", &handshake_hash, hl);
    let server_app = expand_label(hash, &master, b"s ap traffic", &handshake_hash, hl);

    if let Err(e) = t.tcp.write_all(&[20, 3, 3, 0, 1, 1]) {
        return Err(format!("writing to the server failed: {}", e));
    }
    t.write_keys = Some(Keys::new(suite, &client_hs)?);
    if alps {
        // The client's EncryptedExtensions with its ALPS settings for h2, which Chrome leaves empty
        // (draft-vvv-tls-alps; BoringSSL do_send_client_encrypted_extensions; Chromium http_network_session.cc).
        let ours = [8u8, 0, 0, 6, 0, 4, 0x44, 0xcd, 0, 0];
        transcript.extend_from_slice(&ours);
        t.send(22, &ours)?;
    }
    let key = expand_label(hash, &client_hs, b"finished", b"", hl);
    let verify = hmac(hash, &key, &digest(hash, &transcript));
    let mut finished = vec![20u8, 0, 0, hl as u8];
    finished.extend_from_slice(&verify);
    t.send(22, &finished)?;

    t.read_keys = Some(Keys::new(suite, &server_app)?);
    t.write_keys = Some(Keys::new(suite, &client_app)?);
    Ok(t)
}

/// The rest of a TLS 1.2 handshake, after the ServerHello: the server's certificate and key, our key, then each
/// side's ChangeCipherSpec and Finished (RFC 5246, 7.3; RFC 8422).
fn finish_tls12(
    mut t: Tls,
    host: &str,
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
    let rsa_exchange = h.suite == RSA_AES_128_GCM || h.suite == RSA_AES_256_GCM;
    if h.suite == ECDHE_RSA_AES_128_CBC
        || h.suite == ECDHE_RSA_AES_256_CBC
        || h.suite == RSA_AES_128_CBC
        || h.suite == RSA_AES_256_CBC
    {
        return Err(format!(
            "the server chose the CBC cipher suite {:#06x}, which lector offers as Chrome does but does not speak",
            h.suite
        ));
    }
    if !chacha_suite
        && !rsa_exchange
        && h.suite != ECDHE_RSA_AES_128_GCM
        && h.suite != ECDHE_ECDSA_AES_128_GCM
        && h.suite != ECDHE_RSA_AES_256_GCM
        && h.suite != ECDHE_ECDSA_AES_256_GCM
    {
        return Err(format!("the server chose cipher suite {:#06x}, which was not offered", h.suite));
    }
    t.suite = h.suite;
    t.version = 0x0303;

    // Certificate, ServerKeyExchange, maybe CertificateStatus, then ServerHelloDone.
    let mut server_key: Option<(u16, Vec<u8>)> = None;
    let mut cert_key: Option<Key> = None;
    loop {
        let m = message(&mut t, &mut pending)?;
        transcript.extend_from_slice(&m);
        if m[0] == 11 {
            let started = Instant::now();
            let chain = certificates(&m[4..], false)?;
            let key = x509::check_server(&chain, host)?;
            t.check_ms += started.elapsed().as_secs_f64() * 1000.0;
            // The suite names the kind of key: ECDHE_ECDSA or ECDHE_RSA.
            let ecdsa_suite = h.suite == ECDHE_ECDSA_AES_128_GCM
                || h.suite == ECDHE_ECDSA_AES_256_GCM
                || h.suite == ECDHE_ECDSA_CHACHA20_POLY1305;
            let fits = match key {
                Key::Rsa(_, _) => !ecdsa_suite,
                Key::P256(_) => ecdsa_suite,
                Key::P384(_) => ecdsa_suite,
                _ => false,
            };
            if !fits {
                return Err(String::from("the server's certificate has another kind of key than its cipher suite names"));
            }
            t.key = describe(&key);
            cert_key = Some(key);
        } else if m[0] == 12 {
            if rsa_exchange {
                return Err(String::from("the server sent a key exchange in a suite where the client sends the key"));
            }
            let mut c = Cursor { b: &m, p: 4 };
            if c.u8()? != 3 {
                return Err(String::from("the server's key exchange does not name a curve"));
            }
            let group = c.u16()?;
            let n = c.u8()? as usize;
            let point = c.take(n)?.to_vec();
            // The server signs both randoms and its key (RFC 8422 5.4).
            let mut signed = client_random.to_vec();
            signed.extend_from_slice(&h.random);
            signed.extend_from_slice(&m[4..c.p]);
            let started = Instant::now();
            check_signed(&cert_key, &signed, &m[c.p..], false, "key exchange")?;
            t.check_ms += started.elapsed().as_secs_f64() * 1000.0;
            server_key = Some((group, point));
        } else if m[0] == 13 {
            return Err(String::from("the server asks for a client certificate (not supported)"));
        } else if m[0] == 14 {
            break;
        }
    }
    let (shared, key_exchange) = if rsa_exchange {
        // RSA key exchange (RFC 5246, 7.4.7.1): a random premaster secret, led by the version offered, encrypted with
        // the key of the server's certificate.
        let (n, e) = match &cert_key {
            Some(Key::Rsa(n, e)) => (n.clone(), e.clone()),
            _ => return Err(String::from("the server sent no RSA certificate for an RSA key exchange")),
        };
        let mut premaster = vec![0u8; 48];
        random(&mut premaster)?;
        premaster[0] = 3;
        premaster[1] = 3;
        let mut pad = vec![0u8; n.len()];
        random(&mut pad)?;
        let mut i = 0;
        while i < pad.len() {
            // PKCS #1 padding is nonzero: draw again each zero byte.
            let mut one = [0u8; 1];
            let mut tries = 0;
            while pad[i] == 0 && tries < 64 {
                random(&mut one)?;
                pad[i] = one[0];
                tries += 1;
            }
            i += 1;
        }
        let sealed = match rsa::encrypt_pkcs1(&n, &e, &premaster, &pad) {
            Some(c) => c,
            None => return Err(String::from("the server's RSA key cannot be used for a key exchange")),
        };
        let size = sealed.len() + 2;
        let mut m = vec![16u8, ((size >> 16) & 0xff) as u8, ((size >> 8) & 0xff) as u8, (size & 0xff) as u8];
        m.push(((sealed.len() >> 8) & 0xff) as u8);
        m.push((sealed.len() & 0xff) as u8);
        m.extend_from_slice(&sealed);
        (premaster, m)
    } else {
        let (group, theirs) = match server_key {
            Some(k) => k,
            None => return Err(String::from("the server sent no ECDHE key")),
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
        let shared = agree(group, &theirs, secret, &p_secret, &None)?;
        t.group = group;
        let mut m = vec![16u8, 0, 0, ((ours.len() + 1) & 0xff) as u8, (ours.len() & 0xff) as u8];
        m.extend_from_slice(&ours);
        (shared, m)
    };
    transcript.extend_from_slice(&key_exchange);
    t.send(22, &key_exchange)?;

    let hash = suite_hash(h.suite);
    let master = if h.extended_master {
        prf(hash, &shared, b"extended master secret", &digest(hash, &transcript), 48)
    } else {
        let mut randoms = client_random.to_vec();
        randoms.extend_from_slice(&h.random);
        prf(hash, &shared, b"master secret", &randoms, 48)
    };
    let mut seed = h.random.to_vec();
    seed.extend_from_slice(client_random);
    let (k, v) = if chacha_suite { (32, 12) } else { (key_length(h.suite), 4) };
    let block = prf(hash, &master, b"key expansion", &seed, 2 * k + 2 * v);
    // client key, server key, client IV, server IV (RFC 5246, 6.3; AEAD suites have no MAC keys).
    let client_keys = Keys::for_tls12(chacha_suite, &block[..k], &block[2 * k..2 * k + v])?;
    let server_keys = Keys::for_tls12(chacha_suite, &block[k..2 * k], &block[2 * k + v..2 * k + 2 * v])?;

    if let Err(e) = t.tcp.write_all(&[20, 3, 3, 0, 1, 1]) {
        return Err(format!("writing to the server failed: {}", e));
    }
    t.write_keys = Some(client_keys);
    let mut finished = vec![20u8, 0, 0, 12];
    finished.extend_from_slice(&prf(hash, &master, b"client finished", &digest(hash, &transcript), 12));
    transcript.extend_from_slice(&finished);
    t.send(22, &finished)?;

    t.pending_read = Some(server_keys);
    let mut m = message(&mut t, &mut pending)?;
    if m[0] == 4 && h.ticket && t.read_keys.is_none() {
        // A NewSessionTicket before the server's ChangeCipherSpec (RFC 5077, 3.3): part of the handshake, unused.
        transcript.extend_from_slice(&m);
        m = message(&mut t, &mut pending)?;
    }
    if m[0] != 20 || t.read_keys.is_none() {
        return Err(String::from("the server did not finish the handshake"));
    }
    let expected = prf(hash, &master, b"server finished", &digest(hash, &transcript), 12);
    if !same(&m[4..], &expected) {
        return Err(String::from("the server's Finished message does not match the handshake"));
    }
    Ok(t)
}

/// For `lector --fuzz tls FILE`: runs the readers of handshake messages on any bytes.
pub fn exercise(data: &[u8]) {
    let _ = server_hello(data);
    let _ = certificates(data, true);
    let _ = certificates(data, false);
    let _ = alert(data);
    let _ = uncompress_certificate(data);
    let _ = encrypted_extensions(data);
    let key = Some(Key::P256(data.to_vec()));
    let _ = check_signed(&key, b"message", data, true, "test");
    let mut pending = data.to_vec();
    let _ = take_message(&mut pending);
}
