// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! A reader for DER (X.690), the encoding of certificates and of ECDSA signatures. It is strict, as RFC 5280 asks of
//! DER: lengths in their shortest form, one-byte tags only (certificates use no others), nothing left over.

pub const BOOLEAN: u8 = 0x01;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

pub struct Der<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Der<'a> {
    pub fn new(b: &'a [u8]) -> Der<'a> {
        Der { b, p: 0 }
    }

    pub fn done(&self) -> bool {
        self.p >= self.b.len()
    }

    pub fn peek(&self) -> Option<u8> {
        if self.p < self.b.len() {
            Some(self.b[self.p])
        } else {
            None
        }
    }

    /// The next element: its tag, its contents, and the whole element with its header.
    pub fn next(&mut self) -> Option<(u8, &'a [u8], &'a [u8])> {
        let start = self.p;
        if self.p + 2 > self.b.len() {
            return None;
        }
        let tag = self.b[self.p];
        if tag & 0x1f == 0x1f {
            return None;
        }
        let first = self.b[self.p + 1] as usize;
        self.p += 2;
        let length = if first < 0x80 {
            first
        } else {
            let count = first - 0x80;
            if count == 0 || count > 4 || self.p + count > self.b.len() {
                return None;
            }
            let mut n = 0usize;
            let mut i = 0;
            while i < count {
                n = (n << 8) | self.b[self.p + i] as usize;
                i += 1;
            }
            self.p += count;
            // The shortest form: no leading zero byte, and the long form only from 128 up.
            if self.b[self.p - count] == 0 || n < 0x80 {
                return None;
            }
            n
        };
        if length > self.b.len() - self.p {
            return None;
        }
        let contents = &self.b[self.p..self.p + length];
        self.p += length;
        Some((tag, contents, &self.b[start..self.p]))
    }

    /// The contents of the next element, which must have this tag.
    pub fn read(&mut self, tag: u8) -> Option<&'a [u8]> {
        match self.next() {
            Some((t, contents, _)) if t == tag => Some(contents),
            _ => None,
        }
    }

    /// The whole next element, header included, which must have this tag.
    pub fn read_whole(&mut self, tag: u8) -> Option<&'a [u8]> {
        match self.next() {
            Some((t, _, whole)) if t == tag => Some(whole),
            _ => None,
        }
    }
}

/// The magnitude of a non-negative INTEGER in its shortest form: one leading zero only where the next byte's top bit
/// is set. None for a negative or badly encoded one.
pub fn unsigned(contents: &[u8]) -> Option<&[u8]> {
    if contents.is_empty() || contents[0] & 0x80 != 0 {
        return None;
    }
    if contents[0] == 0 {
        if contents.len() == 1 {
            return Some(contents);
        }
        if contents[1] & 0x80 == 0 {
            return None;
        }
        return Some(&contents[1..]);
    }
    Some(contents)
}
