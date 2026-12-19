// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! Checking a server's certificate chain (RFC 5280) against the system's roots, and the server's name against the
//! certificate (RFC 9525). docs/CERTS.md lists every rule and where it comes from; the limits are rustls-webpki's.

use crate::der::{unsigned, Der, BIT_STRING, BOOLEAN, GENERALIZED_TIME, INTEGER, NULL, OCTET_STRING, OID, SEQUENCE, UTC_TIME};
use crate::signature::{verify, Hash, Key, Scheme};
use std::time::{SystemTime, UNIX_EPOCH};

/// Certificates allowed between the server's and the root's.
const MAX_INTERMEDIATES: usize = 6;
/// Signatures checked while looking for a chain.
const MAX_SIGNATURES: usize = 100;

/// Where systems keep their bundle of roots, in the order Go's crypto/x509 (root_linux.go) tries them.
const BUNDLES: [&str; 6] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/pki/tls/cacert.pem",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

// Object identifiers, as the contents of their DER encoding.
const RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const SHA256_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
const SHA384_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
const SHA512_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
const ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x04];
const P256_CURVE: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384_CURVE: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
/// id-ml-dsa-44, -65 and -87 (2.16.840.1.101.3.4.3.17 to .19, RFC 9881): the last byte names the set.
const ML_DSA_PREFIX: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03];

/// The ML-DSA set an algorithm OID names, if it names one.
fn mldsa_set(oid: &[u8]) -> Option<u8> {
    if oid.len() != 9 || !same(&oid[..8], ML_DSA_PREFIX) {
        return None;
    }
    match oid[8] {
        0x11 => Some(44),
        0x12 => Some(65),
        0x13 => Some(87),
        _ => None,
    }
}
const KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const NAME_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x1e];
const CRL_POINTS: &[u8] = &[0x55, 0x1d, 0x1f];
const EXT_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
const SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const ORGANIZATION: &[u8] = &[0x55, 0x04, 0x0a];

/// What lector needs of one certificate; the slices point into its DER.
pub struct Cert<'a> {
    tbs: &'a [u8],
    scheme: Option<Scheme>,
    signature: &'a [u8],
    issuer: &'a [u8],
    subject: &'a [u8],
    not_before: i64,
    not_after: i64,
    key: Option<Key>,
    ca: bool,
    path_len: Option<u64>,
    /// Bit 5 of keyUsage, keyCertSign, if keyUsage is there.
    cert_sign: Option<bool>,
    /// keyEncipherment or keyAgreement is set in the keyUsage (bits 2 and 4), which an ML-DSA key must not have.
    enciphers: bool,
    /// Whether extKeyUsage names serverAuth, if extKeyUsage is there.
    server_auth: Option<bool>,
    alt_names: Option<&'a [u8]>,
    constraints: Option<&'a [u8]>,
    unknown_critical: bool,
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a == b
}

/// The signature algorithm of an AlgorithmIdentifier's contents; None for one lector does not check (SHA-1,
/// RSA-PSS in certificates, Ed25519...). RSA's parameters are NULL or absent, ECDSA's absent (RFC 4055, 5758).
fn scheme(alg: &[u8]) -> Option<Scheme> {
    let mut d = Der::new(alg);
    let oid = d.read(OID)?;
    let rest_is_null = if d.done() {
        true
    } else {
        let null = d.read(NULL)?;
        null.is_empty() && d.done()
    };
    if same(oid, SHA256_RSA) && rest_is_null {
        Some(Scheme::Pkcs1(Hash::Sha256))
    } else if same(oid, SHA384_RSA) && rest_is_null {
        Some(Scheme::Pkcs1(Hash::Sha384))
    } else if same(oid, SHA512_RSA) && rest_is_null {
        Some(Scheme::Pkcs1(Hash::Sha512))
    } else if same(oid, ECDSA_SHA256) && d.done() {
        Some(Scheme::Ecdsa(Hash::Sha256))
    } else if same(oid, ECDSA_SHA384) && d.done() {
        Some(Scheme::Ecdsa(Hash::Sha384))
    } else if same(oid, ECDSA_SHA512) && d.done() {
        Some(Scheme::Ecdsa(Hash::Sha512))
    } else if mldsa_set(oid).is_some() && d.done() {
        // RFC 9881, 2: the parameters are absent.
        match mldsa_set(oid) {
            Some(set) => Some(Scheme::MlDsa(set)),
            None => None,
        }
    } else {
        None
    }
}

/// The contents of a BIT STRING with no unused bits.
fn whole_bytes(bits: &[u8]) -> Option<&[u8]> {
    if bits.is_empty() || bits[0] != 0 {
        return None;
    }
    Some(&bits[1..])
}

/// The key of a SubjectPublicKeyInfo's contents; None for a kind lector does not check.
fn public_key(spki: &[u8]) -> Option<Key> {
    let mut d = Der::new(spki);
    let alg = d.read(SEQUENCE)?;
    let key = whole_bytes(d.read(BIT_STRING)?)?;
    let mut a = Der::new(alg);
    let oid = a.read(OID)?;
    if same(oid, RSA_ENCRYPTION) {
        let mut seq = Der::new(Der::new(key).read(SEQUENCE)?);
        let n = unsigned(seq.read(INTEGER)?)?;
        let e = unsigned(seq.read(INTEGER)?)?;
        if !seq.done() {
            return None;
        }
        return Some(Key::Rsa(n.to_vec(), e.to_vec()));
    }
    if same(oid, EC_PUBLIC_KEY) {
        let curve = a.read(OID)?;
        if same(curve, P256_CURVE) {
            return Some(Key::P256(key.to_vec()));
        }
        if same(curve, P384_CURVE) {
            return Some(Key::P384(key.to_vec()));
        }
    }
    if let Some(set) = mldsa_set(oid) {
        let length = match set {
            44 => 1312,
            65 => 1952,
            _ => 2592,
        };
        if a.done() && key.len() == length {
            return Some(Key::MlDsa(set, key.to_vec()));
        }
    }
    None
}

fn two_digits(b: &[u8], at: usize) -> Option<i64> {
    let a = b[at];
    let c = b[at + 1];
    if !a.is_ascii_digit() || !c.is_ascii_digit() {
        return None;
    }
    Some(((a - b'0') * 10 + (c - b'0')) as i64)
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar (Howard Hinnant's days_from_civil).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Seconds since 1970 of a UTCTime (YYMMDDHHMMSSZ, 50-99 meaning 19xx) or GeneralizedTime (YYYYMMDDHHMMSSZ).
fn time(tag: u8, b: &[u8]) -> Option<i64> {
    let (year, rest) = if tag == UTC_TIME && b.len() == 13 {
        let yy = two_digits(b, 0)?;
        (if yy >= 50 { 1900 + yy } else { 2000 + yy }, 2)
    } else if tag == GENERALIZED_TIME && b.len() == 15 {
        (two_digits(b, 0)? * 100 + two_digits(b, 2)?, 4)
    } else {
        return None;
    };
    if b[b.len() - 1] != b'Z' {
        return None;
    }
    let month = two_digits(b, rest)?;
    let day = two_digits(b, rest + 2)?;
    let hour = two_digits(b, rest + 4)?;
    let minute = two_digits(b, rest + 6)?;
    let second = two_digits(b, rest + 8)?;
    if month < 1 || month > 12 || day < 1 || day > 31 || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second)
}

fn read_time(d: &mut Der) -> Option<i64> {
    let (tag, contents, _) = d.next()?;
    time(tag, contents)
}

/// Reads one certificate (RFC 5280 4.1). An algorithm or key lector does not support is kept as None, so that a
/// root with such a key can still be named; a certificate that is not well formed is refused.
pub fn parse(der: &[u8]) -> Option<Cert> {
    let mut outer = Der::new(der);
    let body = outer.read(SEQUENCE)?;
    if !outer.done() {
        return None;
    }
    let mut c = Der::new(body);
    let tbs = c.read_whole(SEQUENCE)?;
    let alg = c.read(SEQUENCE)?;
    let signature = whole_bytes(c.read(BIT_STRING)?)?;
    if !c.done() {
        return None;
    }
    let mut t = Der::new(Der::new(tbs).read(SEQUENCE)?);
    if t.peek() == Some(0xa0) {
        let version = Der::new(t.read(0xa0)?).read(INTEGER)?;
        if version.len() != 1 || version[0] > 2 {
            return None;
        }
    }
    t.read(INTEGER)?;
    // The algorithm inside the signed part must be the one outside it (RFC 5280 4.1.1.2).
    if !same(t.read(SEQUENCE)?, alg) {
        return None;
    }
    let issuer = t.read_whole(SEQUENCE)?;
    let mut validity = Der::new(t.read(SEQUENCE)?);
    let not_before = read_time(&mut validity)?;
    let not_after = read_time(&mut validity)?;
    let subject = t.read_whole(SEQUENCE)?;
    let key = public_key(t.read(SEQUENCE)?);
    if t.peek() == Some(0x81) {
        t.next()?;
    }
    if t.peek() == Some(0x82) {
        t.next()?;
    }
    let mut cert = Cert {
        tbs,
        scheme: scheme(alg),
        signature,
        issuer,
        subject,
        not_before,
        not_after,
        key,
        ca: false,
        path_len: None,
        cert_sign: None,
        enciphers: false,
        server_auth: None,
        alt_names: None,
        constraints: None,
        unknown_critical: false,
    };
    if t.peek() == Some(0xa3) {
        let mut list = Der::new(Der::new(t.read(0xa3)?).read(SEQUENCE)?);
        let mut seen: Vec<&[u8]> = Vec::new();
        while !list.done() {
            let mut e = Der::new(list.read(SEQUENCE)?);
            let oid = e.read(OID)?;
            let mut critical = false;
            if e.peek() == Some(BOOLEAN) {
                let b = e.read(BOOLEAN)?;
                critical = b.len() == 1 && b[0] != 0;
            }
            let value = e.read(OCTET_STRING)?;
            if !e.done() {
                return None;
            }
            // An extension may appear only once (RFC 5280 4.2).
            let mut i = 0;
            while i < seen.len() {
                if same(seen[i], oid) {
                    return None;
                }
                i += 1;
            }
            seen.push(oid);
            if same(oid, BASIC_CONSTRAINTS) {
                let mut v = Der::new(Der::new(value).read(SEQUENCE)?);
                if v.peek() == Some(BOOLEAN) {
                    let b = v.read(BOOLEAN)?;
                    cert.ca = b.len() == 1 && b[0] != 0;
                }
                if v.peek() == Some(INTEGER) {
                    let n = unsigned(v.read(INTEGER)?)?;
                    if n.len() > 7 {
                        return None;
                    }
                    let mut x = 0u64;
                    let mut k = 0;
                    while k < n.len() {
                        x = (x << 8) | n[k] as u64;
                        k += 1;
                    }
                    cert.path_len = Some(x);
                }
            } else if same(oid, KEY_USAGE) {
                let bits = Der::new(value).read(BIT_STRING)?;
                cert.cert_sign = Some(bits.len() >= 2 && bits[1] & 0x04 != 0);
                cert.enciphers = bits.len() >= 2 && bits[1] & 0x28 != 0;
            } else if same(oid, EXT_KEY_USAGE) {
                let mut v = Der::new(Der::new(value).read(SEQUENCE)?);
                let mut found = false;
                while !v.done() {
                    if same(v.read(OID)?, SERVER_AUTH) {
                        found = true;
                    }
                }
                cert.server_auth = Some(found);
            } else if same(oid, SUBJECT_ALT_NAME) {
                cert.alt_names = Some(Der::new(value).read(SEQUENCE)?);
            } else if same(oid, NAME_CONSTRAINTS) {
                cert.constraints = Some(Der::new(value).read(SEQUENCE)?);
            } else if !same(oid, CRL_POINTS) && critical {
                cert.unknown_critical = true;
            }
        }
    }
    if !t.done() {
        return None;
    }
    Some(cert)
}

/// A Name as people read it: its common name and organization.
pub fn name_text(name: &[u8]) -> String {
    let mut cn = String::new();
    let mut org = String::new();
    let mut d = Der::new(name);
    if let Some(body) = d.read(SEQUENCE) {
        let mut sets = Der::new(body);
        while let Some((_, set, _)) = sets.next() {
            let mut items = Der::new(set);
            while let Some((_, item, _)) = items.next() {
                let mut pair = Der::new(item);
                let oid = match pair.read(OID) {
                    Some(o) => o,
                    None => continue,
                };
                let value = match pair.next() {
                    Some((_, v, _)) => String::from_utf8_lossy(v).to_string(),
                    None => continue,
                };
                if same(oid, COMMON_NAME) && cn.is_empty() {
                    cn = value;
                } else if same(oid, ORGANIZATION) && org.is_empty() {
                    org = value;
                }
            }
        }
    }
    if cn.is_empty() {
        cn = org.clone();
    } else if !org.is_empty() && org != cn {
        cn = format!("{} ({})", cn, org);
    }
    if cn.is_empty() {
        String::from("an unnamed issuer")
    } else {
        cn
    }
}

fn lower(b: &[u8]) -> Vec<u8> {
    let mut v = b.to_vec();
    let mut i = 0;
    while i < v.len() {
        v[i] = v[i].to_ascii_lowercase();
        i += 1;
    }
    v
}

fn ends_with(name: &[u8], tail: &[u8]) -> bool {
    name.len() >= tail.len() && same(&name[name.len() - tail.len()..], tail)
}

/// The four bytes of a dotted IPv4 address.
fn ipv4(host: &[u8]) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut part = 0;
    let mut value = 0u32;
    let mut digits = 0;
    let mut i = 0;
    while i <= host.len() {
        if i == host.len() || host[i] == b'.' {
            if digits == 0 || value > 255 || part > 3 {
                return None;
            }
            out[part] = value as u8;
            part += 1;
            value = 0;
            digits = 0;
        } else if host[i].is_ascii_digit() && digits < 3 {
            value = value * 10 + (host[i] - b'0') as u32;
            digits += 1;
        } else {
            return None;
        }
        i += 1;
    }
    if part == 4 {
        Some(out)
    } else {
        None
    }
}

/// Whether a dNSName of the certificate names the host (RFC 9525 6.3): exact, or a wildcard that is the whole
/// leftmost label and stands for exactly one label, with at least two labels after it.
fn dns_matches(pattern: &[u8], host: &[u8]) -> bool {
    let p = lower(pattern);
    if same(&p, host) {
        return true;
    }
    if p.len() < 3 || p[0] != b'*' || p[1] != b'.' {
        return false;
    }
    let rest = &p[2..];
    let mut dots = 0;
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == b'*' {
            return false;
        }
        if rest[i] == b'.' {
            dots += 1;
        }
        i += 1;
    }
    if dots == 0 {
        return false;
    }
    let mut first = 0;
    while first < host.len() && host[first] != b'.' {
        first += 1;
    }
    first > 0 && first < host.len() && same(&host[first + 1..], rest)
}

/// The sixteen bytes of an IPv6 address in text (RFC 4291 2.2, without an embedded IPv4 part), with or without
/// the brackets of a URL.
fn ipv6(text: &[u8]) -> Option<[u8; 16]> {
    let mut t = text;
    if t.len() >= 2 && t[0] == b'[' && t[t.len() - 1] == b']' {
        t = &t[1..t.len() - 1];
    }
    let mut head: Vec<u16> = Vec::new();
    let mut tail: Vec<u16> = Vec::new();
    let mut gap = false;
    let mut i = 0;
    if t.len() >= 2 && t[0] == b':' && t[1] == b':' {
        gap = true;
        i = 2;
    }
    while i < t.len() {
        let mut value = 0u32;
        let mut digits = 0;
        while i < t.len() && t[i] != b':' {
            let d = match t[i] {
                b'0'..=b'9' => t[i] - b'0',
                b'a'..=b'f' => t[i] - b'a' + 10,
                b'A'..=b'F' => t[i] - b'A' + 10,
                _ => return None,
            };
            value = value * 16 + d as u32;
            digits += 1;
            if digits > 4 {
                return None;
            }
            i += 1;
        }
        if digits == 0 {
            return None;
        }
        if gap {
            tail.push(value as u16);
        } else {
            head.push(value as u16);
        }
        if i < t.len() {
            i += 1;
            if i < t.len() && t[i] == b':' {
                if gap {
                    return None;
                }
                gap = true;
                i += 1;
            } else if i == t.len() {
                return None;
            }
        }
    }
    let count = head.len() + tail.len();
    if count > 8 || (!gap && count != 8) || (gap && count == 8) {
        return None;
    }
    let mut out = [0u8; 16];
    let mut k = 0;
    while k < head.len() {
        out[2 * k] = (head[k] >> 8) as u8;
        out[2 * k + 1] = head[k] as u8;
        k += 1;
    }
    k = 0;
    while k < tail.len() {
        let at = 8 - tail.len() + k;
        out[2 * at] = (tail[k] >> 8) as u8;
        out[2 * at + 1] = tail[k] as u8;
        k += 1;
    }
    Some(out)
}

/// The address of a host given as an IP address, as the bytes of an iPAddress name.
fn address_of(host: &[u8]) -> Option<Vec<u8>> {
    if let Some(a) = ipv4(host) {
        return Some(a.to_vec());
    }
    match ipv6(host) {
        Some(a) => Some(a.to_vec()),
        None => None,
    }
}

/// Whether the certificate's subjectAltName names the host; the Common Name is never used (RFC 9525).
fn names_host(alt_names: &[u8], host: &[u8]) -> bool {
    let ip = address_of(host);
    let mut d = Der::new(alt_names);
    while let Some((tag, value, _)) = d.next() {
        match &ip {
            Some(addr) => {
                if tag == 0x87 && same(value, addr) {
                    return true;
                }
            }
            None => {
                if tag == 0x82 && dns_matches(value, host) {
                    return true;
                }
            }
        }
    }
    false
}

/// The names a certificate is for, to say so when the host is not one of them.
fn listed_names(alt_names: &[u8]) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut d = Der::new(alt_names);
    while let Some((tag, value, _)) = d.next() {
        let text = if tag == 0x82 {
            String::from_utf8_lossy(value).to_string()
        } else if tag == 0x87 && value.len() == 4 {
            format!("{}.{}.{}.{}", value[0], value[1], value[2], value[3])
        } else {
            continue;
        };
        count += 1;
        if count <= 4 {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&text);
        }
    }
    if count > 4 {
        out.push_str(&format!(" and {} more", count - 4));
    }
    if out.is_empty() {
        out.push_str("no name");
    }
    out
}

/// The host of a URI (RFC 3986): between "//" (and any "user@") and the port or path.
fn uri_host(uri: &[u8]) -> &[u8] {
    let mut i = 0;
    while i + 2 < uri.len() && !(uri[i] == b':' && uri[i + 1] == b'/' && uri[i + 2] == b'/') {
        i += 1;
    }
    if i + 2 >= uri.len() {
        return &uri[..0];
    }
    let mut start = i + 3;
    let mut end = start;
    while end < uri.len() && uri[end] != b'/' && uri[end] != b'?' && uri[end] != b'#' {
        if uri[end] == b'@' {
            start = end + 1;
        }
        end += 1;
    }
    let mut colon = end;
    let mut k = start;
    while k < end {
        if uri[k] == b':' {
            colon = k;
        }
        k += 1;
    }
    &uri[start..colon]
}

/// Whether one name falls under one constraint of the same form (RFC 5280 4.2.1.10). A DNS name: the constraint's
/// name or any name below it. A mail address: that address if the constraint has an "@", else any address at that
/// host, or below it if the constraint starts with ".". A URI's host: that host, or below it with a leading ".".
/// An address: under base and mask.
fn under(form: u8, name: &[u8], base: &[u8]) -> bool {
    let n = lower(name);
    let c = lower(base);
    if form == 0x87 {
        if base.len() != 2 * name.len() {
            return false;
        }
        let mut i = 0;
        while i < name.len() {
            let mask = base[name.len() + i];
            if name[i] & mask != base[i] & mask {
                return false;
            }
            i += 1;
        }
        return true;
    }
    let host: Vec<u8> = if form == 0x81 {
        let mut at = n.len();
        let mut i = 0;
        while i < n.len() {
            if n[i] == b'@' {
                at = i;
            }
            i += 1;
        }
        let mut has_at = false;
        i = 0;
        while i < c.len() {
            if c[i] == b'@' {
                has_at = true;
            }
            i += 1;
        }
        if has_at {
            return same(&n, &c);
        }
        if at == n.len() {
            return false;
        }
        n[at + 1..].to_vec()
    } else if form == 0x86 {
        uri_host(&n).to_vec()
    } else {
        n.clone()
    };
    if c.is_empty() {
        return true;
    }
    if form != 0x82 && c[0] == b'.' {
        return ends_with(&host, &c);
    }
    if same(&host, &c) {
        return true;
    }
    if form != 0x82 {
        return false;
    }
    let mut dotted = vec![b'.'];
    dotted.extend_from_slice(&c);
    ends_with(&host, &dotted)
}

/// Whether a wildcard name "*.rest" could stand for a name under `base`: the star is one label, so `base` would be
/// that label and "rest" (CVE-2025-61727: Go let "*.example.com" through an excluded "bar.example.com").
fn wildcard_reaches(name: &[u8], base: &[u8]) -> bool {
    if name.len() < 3 || name[0] != b'*' || name[1] != b'.' {
        return false;
    }
    let rest = lower(&name[2..]);
    let b = lower(base);
    if b.len() < rest.len() + 2 || !ends_with(&b, &rest) || b[b.len() - rest.len() - 1] != b'.' {
        return false;
    }
    let label = &b[..b.len() - rest.len() - 1];
    let mut i = 0;
    while i < label.len() {
        if label[i] == b'.' {
            return false;
        }
        i += 1;
    }
    !label.is_empty()
}

/// Comparisons of names with constraints allowed in one chain, as rustls-webpki allows (x509-limbo's nc-dos cases).
const MAX_COMPARISONS: usize = 250_000;

/// Whether the subjectAltName entries of one certificate meet an issuer's NameConstraints: for each form that has
/// permitted subtrees, one of them; no excluded one. A form lector cannot compare (otherName, directoryName...) that
/// appears both in the constraints and in the names refuses the chain, so nothing unchecked passes.
fn names_allowed(constraints: &[u8], names: &[u8], comparisons: &mut usize) -> bool {
    let mut entries = Der::new(names);
    while let Some((tag, value, _)) = entries.next() {
        let known = tag == 0x81 || tag == 0x82 || tag == 0x86 || tag == 0x87;
        let mut lists = Der::new(constraints);
        while let Some((kind, subtrees, _)) = lists.next() {
            let mut list = Der::new(subtrees);
            let mut any = false;
            let mut hit = false;
            while let Some((_, subtree, _)) = list.next() {
                *comparisons += 1;
                if *comparisons > MAX_COMPARISONS {
                    return false;
                }
                let (form, base) = match Der::new(subtree).next() {
                    Some((f, b, _)) => (f, b),
                    None => return false,
                };
                if form != tag {
                    continue;
                }
                if !known {
                    return false;
                }
                any = true;
                if under(tag, value, base) || (kind == 0xa1 && tag == 0x82 && wildcard_reaches(value, base)) {
                    hit = true;
                }
            }
            if kind == 0xa0 && any && !hit {
                return false;
            }
            if kind == 0xa1 && hit {
                return false;
            }
        }
    }
    true
}

/// Whether an issuer's name constraints allow the names of every certificate under it in the path (RFC 5280 6.1.3:
/// all of them, except self-issued CA certificates).
fn constraints_allow(issuer: &Cert, path: &[usize], sent: &[Cert], comparisons: &mut usize) -> bool {
    let constraints = match issuer.constraints {
        Some(c) => c,
        None => return true,
    };
    let mut i = 0;
    while i < path.len() {
        let c = &sent[path[i]];
        let self_issued = i > 0 && same(c.issuer, c.subject);
        if !self_issued {
            if let Some(names) = c.alt_names {
                if !names_allowed(constraints, names, comparisons) {
                    return false;
                }
            }
        }
        i += 1;
    }
    true
}

/// Whether NameConstraints are well formed: at least one list of subtrees, none empty, and every DNS name in them a
/// valid one (RFC 5280 4.2.1.10 allows no leading "." there).
fn constraints_well_formed(constraints: &[u8]) -> bool {
    let mut lists = Der::new(constraints);
    let mut count = 0;
    while let Some((kind, subtrees, _)) = lists.next() {
        if (kind != 0xa0 && kind != 0xa1) || subtrees.is_empty() {
            return false;
        }
        count += 1;
        let mut list = Der::new(subtrees);
        while let Some((_, subtree, _)) = list.next() {
            if let Some((form, base, _)) = Der::new(subtree).next() {
                if form == 0x82 && !base.is_empty() && !valid_dns(base, false) {
                    return false;
                }
            } else {
                return false;
            }
        }
    }
    count > 0 && lists.done()
}

/// Whether a dNSName is a valid DNS name (RFC 5280 4.2.1.6, the preferred syntax of RFC 1034): labels of letters,
/// digits and hyphens, 1 to 63 bytes, no hyphen at either end; with `wildcard`, a leading "*." is allowed.
fn valid_dns(name: &[u8], wildcard: bool) -> bool {
    let mut n = name;
    if wildcard && n.len() > 2 && n[0] == b'*' && n[1] == b'.' {
        n = &n[2..];
    }
    if n.is_empty() || n.len() > 253 {
        return false;
    }
    let mut start = 0;
    let mut i = 0;
    while i <= n.len() {
        if i == n.len() || n[i] == b'.' {
            let label = &n[start..i];
            if label.is_empty() || label.len() > 63 || label[0] == b'-' || label[label.len() - 1] == b'-' {
                return false;
            }
            start = i + 1;
        } else if !(n[i].is_ascii_alphanumeric() || n[i] == b'-') {
            return false;
        }
        i += 1;
    }
    true
}

fn date(seconds: i64) -> String {
    if seconds < 0 {
        return String::from("a date before 1970");
    }
    let days = seconds / 86400;
    // civil_from_days (Howard Hinnant).
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02}", year, month, day)
}

fn check_dates(cert: &Cert, now: i64, whose: &str) -> Result<(), String> {
    if now < cert.not_before {
        return Err(format!("{} is not valid until {}", whose, date(cert.not_before)));
    }
    if now > cert.not_after {
        return Err(format!("{} expired on {}", whose, date(cert.not_after)));
    }
    Ok(())
}

/// Whether a CA's pathLenConstraint forbids `below` CA certificates under it.
fn too_deep(path_len: Option<u64>, below: usize) -> bool {
    match path_len {
        Some(n) => below as u64 > n,
        None => false,
    }
}

/// Whether `issuer` signed `child`, counting the signature against the budget.
fn signed_by(child: &Cert, issuer: &Cert, budget: &mut usize) -> bool {
    if !same(child.issuer, issuer.subject) || *budget == 0 {
        return false;
    }
    *budget -= 1;
    match (&issuer.key, child.scheme) {
        (Some(key), Some(scheme)) => verify(key, scheme, child.tbs, child.signature),
        _ => false,
    }
}

/// Why a CA certificate may not issue the next one down, if it may not: dates, CA, key usages, extensions, name
/// constraints. `below` counts the CA certificates under it that are not self-issued.
fn ca_problem(ca: &Cert, below: usize, path: &[usize], sent: &[Cert], now: i64, comparisons: &mut usize) -> Option<String> {
    let whose = format!("the certificate of {}", name_text(ca.subject));
    if let Err(e) = check_dates(ca, now, &whose) {
        return Some(e);
    }
    if !ca.ca || ca.cert_sign == Some(false) {
        return Some(format!("{} is not allowed to sign certificates", whose));
    }
    if ca.subject.len() <= 2 {
        return Some(String::from("a CA certificate has an empty subject"));
    }
    if ca.server_auth == Some(false) {
        return Some(format!("{} is not allowed for servers", whose));
    }
    if too_deep(ca.path_len, below) {
        return Some(format!("{} allows fewer certificates under it", whose));
    }
    if ca.unknown_critical {
        return Some(format!("{} has a critical extension lector does not know", whose));
    }
    if let Some(c) = ca.constraints {
        if !constraints_well_formed(c) {
            return Some(format!("{} has malformed name constraints", whose));
        }
    }
    if !constraints_allow(ca, path, sent, comparisons) {
        return Some(format!("{} does not allow these names (or they take too long to compare)", whose));
    }
    None
}

/// Looks for a path from the certificate at the top of `path` up to a root: a root that signed it, else one of the
/// certificates the server sent, which must be a CA allowed to, and so on up. `below` counts the CA certificates
/// under the next issuer that are not self-issued.
fn chain_up(
    path: &mut Vec<usize>,
    below: usize,
    sent: &[Cert],
    used: &mut Vec<bool>,
    roots: &[Cert],
    now: i64,
    budget: &mut usize,
    comparisons: &mut usize,
    why: &mut String,
) -> bool {
    let cert = &sent[path[path.len() - 1]];
    let mut i = 0;
    while i < roots.len() {
        let root = &roots[i];
        if same(cert.issuer, root.subject) {
            match ca_problem(root, below, path, sent, now, comparisons) {
                Some(e) => *why = format!("the root: {}", e),
                None => {
                    if signed_by(cert, root, budget) {
                        return true;
                    }
                    *why = format!("the signature by the root {} does not verify", name_text(root.subject));
                }
            }
        }
        i += 1;
    }
    if path.len() > MAX_INTERMEDIATES {
        *why = String::from("the chain is longer than lector allows (6 certificates between the server and the root)");
        return false;
    }
    i = 1;
    while i < sent.len() {
        let ca = &sent[i];
        if !used[i] && same(ca.subject, cert.issuer) {
            if let Some(e) = ca_problem(ca, below, path, sent, now, comparisons) {
                *why = e;
            } else if !signed_by(cert, ca, budget) {
                *why = format!("the signature by {} does not verify", name_text(ca.subject));
            } else {
                used[i] = true;
                path.push(i);
                let next = if same(ca.issuer, ca.subject) { below } else { below + 1 };
                if chain_up(path, next, sent, used, roots, now, budget, comparisons, why) {
                    return true;
                }
                path.pop();
                used[i] = false;
            }
        }
        i += 1;
    }
    false
}

fn base64_value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// The certificates of a PEM file (RFC 7468): base64 between BEGIN and END CERTIFICATE lines.
pub fn pem_certificates(text: &[u8]) -> Vec<Vec<u8>> {
    let begin = b"-----BEGIN CERTIFICATE-----";
    let end = b"-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut i = 0;
    while i + begin.len() <= text.len() {
        if !same(&text[i..i + begin.len()], begin) {
            i += 1;
            continue;
        }
        i += begin.len();
        let mut der = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0;
        let mut good = false;
        while i < text.len() {
            if text[i] == b'-' {
                good = i + end.len() <= text.len() && same(&text[i..i + end.len()], end);
                break;
            }
            if let Some(v) = base64_value(text[i]) {
                acc = (acc << 6) | v;
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    der.push((acc >> bits) as u8);
                    acc &= (1 << bits) - 1;
                }
            }
            i += 1;
        }
        if good {
            out.push(der);
        }
    }
    out
}

/// The system's roots, as DER: the file named by SSL_CERT_FILE, else the first bundle that exists.
pub fn system_roots() -> Result<Vec<Vec<u8>>, String> {
    if let Ok(path) = std::env::var("SSL_CERT_FILE") {
        return match std::fs::read(&path) {
            Ok(text) => Ok(pem_certificates(&text)),
            Err(e) => Err(format!("cannot read the roots in SSL_CERT_FILE ({}): {}", path, e)),
        };
    }
    let mut i = 0;
    while i < BUNDLES.len() {
        if let Ok(text) = std::fs::read(BUNDLES[i]) {
            return Ok(pem_certificates(&text));
        }
        i += 1;
    }
    Err(String::from("found no bundle of root certificates on this system (see docs/CERTS.md; SSL_CERT_FILE can name one)"))
}

/// Checks the server's chain (DER, the server's own certificate first) for `host`, now, against the system's roots;
/// returns the server's key.
pub fn check_server(chain: &[Vec<u8>], host: &str) -> Result<Key, String> {
    if chain.is_empty() {
        return Err(String::from("the server sent no certificate"));
    }
    let roots_der = system_roots()?;
    let now = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => return Err(String::from("the system clock is before 1970")),
    };
    check_chain(chain, host, &roots_der, now)
}

/// Checks a chain for `host` at `now` (seconds since 1970) against the given roots (DER).
pub fn check_chain(chain: &[Vec<u8>], host: &str, roots_der: &[Vec<u8>], now: i64) -> Result<Key, String> {
    if chain.is_empty() {
        return Err(String::from("the server sent no certificate"));
    }
    let mut roots = Vec::new();
    let mut i = 0;
    while i < roots_der.len() {
        if let Some(c) = parse(&roots_der[i]) {
            roots.push(c);
        }
        i += 1;
    }
    let mut sent = Vec::new();
    i = 0;
    while i < chain.len() {
        match parse(&chain[i]) {
            Some(c) => sent.push(c),
            None => {
                if i == 0 {
                    return Err(String::from("the server's certificate is not well formed"));
                }
                // A broken extra certificate is left out of the search; the chain may not need it.
            }
        }
        i += 1;
    }
    let leaf = &sent[0];
    let mut host_bytes = lower(host.as_bytes());
    if host_bytes.last() == Some(&b'.') {
        host_bytes.pop();
    }
    match leaf.alt_names {
        Some(names) => {
            if !names_host(names, &host_bytes) {
                return Err(format!("the certificate is for {}, not {}", listed_names(names), host));
            }
        }
        None => return Err(String::from("the certificate names no host (it has no subjectAltName)")),
    }
    check_dates(leaf, now, "the certificate")?;
    if leaf.ca {
        return Err(String::from("the server's certificate is a CA's"));
    }
    if leaf.server_auth == Some(false) {
        return Err(String::from("the certificate is not allowed for servers"));
    }
    if leaf.unknown_critical {
        return Err(String::from("the certificate has a critical extension lector does not know"));
    }
    if let Some(Key::MlDsa(_, _)) = &leaf.key {
        if leaf.enciphers {
            return Err(String::from("the certificate's ML-DSA key is marked for encryption or key agreement (RFC 9881, 5)"));
        }
    }
    if leaf.cert_sign == Some(true) {
        return Err(String::from("the server's certificate claims to sign certificates without being a CA's"));
    }
    if leaf.constraints.is_some() {
        return Err(String::from("the server's certificate carries name constraints, which only a CA's may"));
    }
    if let Some(names) = leaf.alt_names {
        let mut d = Der::new(names);
        while let Some((tag, value, _)) = d.next() {
            if tag == 0x82 && !valid_dns(value, true) {
                return Err(format!("the certificate has a malformed name: {}", String::from_utf8_lossy(value)));
            }
        }
    }
    let key = match &leaf.key {
        Some(Key::Rsa(n, e)) => {
            let mut start = 0;
            while start < n.len() && n[start] == 0 {
                start += 1;
            }
            let bits = if start < n.len() { 8 * (n.len() - start) - n[start].leading_zeros() as usize } else { 0 };
            if bits < 2048 || bits > 8192 {
                return Err(format!("the certificate's RSA key has about {} bits; lector accepts 2048 to 8192", bits));
            }
            Key::Rsa(n.clone(), e.clone())
        }
        Some(k) => k.clone(),
        None => return Err(String::from("the certificate's key is of a kind lector does not check (it checks RSA, P-256, P-384 and ML-DSA)")),
    };
    let mut used = vec![false; sent.len()];
    used[0] = true;
    let mut budget = MAX_SIGNATURES;
    let mut why = format!(
        "no root this system trusts issued {}, and the server did not send a certificate that leads to one",
        name_text(leaf.issuer)
    );
    let mut path = vec![0usize];
    let mut comparisons = 0;
    if !chain_up(&mut path, 0, &sent, &mut used, &roots, now, &mut budget, &mut comparisons, &mut why) {
        return Err(why);
    }
    Ok(key)
}

/// For `lector --fuzz x509 FILE`: runs this file's readers and checks on any bytes, the input standing for a
/// certificate, its own issuer and root.
pub fn exercise(der: &[u8]) {
    if let Some(c) = parse(der) {
        let _ = name_text(c.issuer);
        let _ = name_text(c.subject);
        if let Some(names) = c.alt_names {
            let _ = names_host(names, b"www.example.com");
            let _ = names_host(names, b"192.0.2.1");
            let _ = listed_names(names);
        }
        let _ = check_dates(&c, 1_766_000_000, "the certificate");
        let mut budget = 1;
        let _ = signed_by(&c, &c, &mut budget);
    }
    let _ = ipv6(der);
    let _ = uri_host(der);
    let chain = vec![der.to_vec(), der.to_vec()];
    let roots = vec![der.to_vec()];
    let _ = check_chain(&chain, "www.example.com", &roots, 1_766_000_000);
    let _ = pem_certificates(der);
}
