// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! The keyboard as the X protocol defines it, with no Xlib or XKB: from a key code and the modifiers held, the
//! keysym (X Window System Protocol, chapter 5, "Keyboards"), and from a keysym, the character it types (Markus
//! Kuhn's keysym2ucs.c). xcb-util-keysyms (`xcb_key_symbols_get_keysym`, `xcb_convert_case`) was read for the same
//! rules in C. docs/WINDOW.md lists the sources.
//!
//! Not covered: XKB's own groups and levels beyond the two groups of the core protocol, dead keys and composing
//! (a dead key types nothing), and input methods.

use crate::keysym_table::KEYSYM_UNICODE;

pub const SHIFT: u16 = 0x0001;
pub const LOCK: u16 = 0x0002;
pub const CONTROL: u16 = 0x0004;
/// Alt on every common layout.
pub const MOD1: u16 = 0x0008;

pub const NO_SYMBOL: u32 = 0;
pub const BACKSPACE: u32 = 0xff08;
pub const TAB: u32 = 0xff09;
/// What Shift + Tab gives in most layouts.
pub const ISO_LEFT_TAB: u32 = 0xfe20;
pub const RETURN: u32 = 0xff0d;
pub const ESCAPE: u32 = 0xff1b;
pub const HOME: u32 = 0xff50;
pub const LEFT: u32 = 0xff51;
pub const UP: u32 = 0xff52;
pub const RIGHT: u32 = 0xff53;
pub const DOWN: u32 = 0xff54;
pub const PAGE_UP: u32 = 0xff55;
pub const PAGE_DOWN: u32 = 0xff56;
pub const END: u32 = 0xff57;
pub const KP_ENTER: u32 = 0xff8d;
pub const KP_HOME: u32 = 0xff95;
pub const KP_LEFT: u32 = 0xff96;
pub const KP_UP: u32 = 0xff97;
pub const KP_RIGHT: u32 = 0xff98;
pub const KP_DOWN: u32 = 0xff99;
pub const KP_PAGE_UP: u32 = 0xff9a;
pub const KP_PAGE_DOWN: u32 = 0xff9b;
pub const KP_END: u32 = 0xff9c;
pub const KP_DELETE: u32 = 0xff9f;
pub const F4: u32 = 0xffc1;
pub const F5: u32 = 0xffc2;
pub const F6: u32 = 0xffc3;
pub const F12: u32 = 0xffc9;
pub const DELETE: u32 = 0xffff;
const MODE_SWITCH: u32 = 0xff7e;
const NUM_LOCK: u32 = 0xff7f;
const CAPS_LOCK: u32 = 0xffe5;
const SHIFT_LOCK: u32 = 0xffe6;

pub struct Keymap {
    min: u8,
    per: usize,
    syms: Vec<u32>,
    /// The modifier bit that switches to group 2 (the one Mode_switch is on), and the one of Num_Lock; 0 if none.
    group: u16,
    num_lock: u16,
    /// What Lock means: Caps Lock, Shift Lock, or nothing.
    caps: bool,
    shift_lock: bool,
}

/// Whether `k` is a keypad keysym: 0xFF80 to 0xFFBD, or a vendor's 0x11000000 to 0x1100FFFF.
fn keypad(k: u32) -> bool {
    (k >= 0xff80 && k <= 0xffbd) || (k >= 0x1100_0000 && k <= 0x1100_ffff)
}

/// The lowercase and uppercase forms of a keysym, for Latin-1 and Latin-2 as xcb_convert_case gives them; any
/// other keysym is its own two forms.
pub fn cases(k: u32) -> (u32, u32) {
    let (mut lower, mut upper) = (k, k);
    if k >> 8 == 0 {
        if (k >= 0x41 && k <= 0x5a) || (k >= 0xc0 && k <= 0xd6) || (k >= 0xd8 && k <= 0xde) {
            lower = k + 0x20;
        } else if (k >= 0x61 && k <= 0x7a) || (k >= 0xe0 && k <= 0xf6) || (k >= 0xf8 && k <= 0xfe) {
            upper = k - 0x20;
        }
    } else if k >> 8 == 1 {
        if k == 0x1a1 {
            lower = 0x1b1;
        } else if (k >= 0x1a3 && k <= 0x1a6) || (k >= 0x1a9 && k <= 0x1ac) || (k >= 0x1ae && k <= 0x1af) {
            lower = k + 0x10;
        } else if k == 0x1b1 {
            upper = 0x1a1;
        } else if (k >= 0x1b3 && k <= 0x1b6) || (k >= 0x1b9 && k <= 0x1bc) || (k >= 0x1be && k <= 0x1bf) {
            upper = k - 0x10;
        } else if k >= 0x1c0 && k <= 0x1de {
            lower = k + 0x20;
        } else if k >= 0x1e0 && k <= 0x1fe {
            upper = k - 0x20;
        }
    }
    (lower, upper)
}

impl Keymap {
    /// The map from GetKeyboardMapping (`per` keysyms for each code from `min`) and GetModifierMapping (`mods_per`
    /// codes for each of the 8 modifiers).
    pub fn new(min: u8, per: usize, syms: Vec<u32>, mods_per: usize, mods: &[u8]) -> Keymap {
        let mut m = Keymap { min, per, syms, group: 0, num_lock: 0, caps: false, shift_lock: false };
        let mut modifier = 0;
        while modifier < 8 {
            let mut k = 0;
            while k < mods_per && modifier * mods_per + k < mods.len() {
                let code = mods[modifier * mods_per + k];
                if code != 0 {
                    let mut c = 0;
                    while c < m.per {
                        let sym = m.raw(code, c);
                        if modifier == 1 {
                            m.caps = m.caps || sym == CAPS_LOCK;
                            m.shift_lock = m.shift_lock || sym == SHIFT_LOCK;
                        } else if modifier >= 3 {
                            if sym == MODE_SWITCH {
                                m.group = 1 << modifier;
                            }
                            if sym == NUM_LOCK {
                                m.num_lock = 1 << modifier;
                            }
                        }
                        c += 1;
                    }
                }
                k += 1;
            }
            modifier += 1;
        }
        m
    }

    fn raw(&self, code: u8, column: usize) -> u32 {
        if code < self.min || column >= self.per {
            return NO_SYMBOL;
        }
        let i = (code - self.min) as usize * self.per + column;
        if i < self.syms.len() { self.syms[i] } else { NO_SYMBOL }
    }

    /// The keysym of key `code` with the modifiers `state`, by the rules of the protocol's chapter 5.
    pub fn keysym(&self, code: u8, state: u16) -> u32 {
        // The list without its trailing NoSymbols: one keysym K counts as "K NoSymbol K NoSymbol", two as
        // "K1 K2 K1 K2", three as "K1 K2 K3 NoSymbol".
        let mut n = self.per;
        while n > 0 && self.raw(code, n - 1) == NO_SYMBOL {
            n -= 1;
        }
        let at = |i: usize| -> u32 {
            let j = if n == 1 && i >= 2 { i - 2 } else if n == 2 && i >= 2 { i - 2 } else { i };
            if j < n { self.raw(code, j) } else { NO_SYMBOL }
        };
        let base = if self.group != 0 && state & self.group != 0 { 2 } else { 0 };
        let mut first = at(base);
        let mut second = at(base + 1);
        // A group whose second keysym is NoSymbol: the first's two cases if it has them, else the first twice.
        if second == NO_SYMBOL {
            let (lower, upper) = cases(first);
            if lower != upper {
                first = lower;
                second = upper;
            } else {
                second = first;
            }
        }
        let shift = state & SHIFT != 0;
        let lock = state & LOCK != 0;
        if self.num_lock != 0 && state & self.num_lock != 0 && keypad(second) {
            return if shift || (lock && self.shift_lock && !self.caps) { first } else { second };
        }
        if !shift && !lock {
            return first;
        }
        if !shift && lock && self.caps {
            return cases(first).1;
        }
        if shift && lock && self.caps {
            return cases(second).1;
        }
        // Shift, or a Lock that means Shift Lock; a Lock that means neither changes nothing.
        if shift || (lock && self.shift_lock) {
            return second;
        }
        first
    }
}

/// The character a keysym types, if it types one: Latin-1 and 0x01000000 + code point directly, the keypad's
/// digits and signs, and the legacy keysyms of keysym2ucs.c's table.
pub fn char_of(k: u32) -> Option<u32> {
    if (k >= 0x20 && k <= 0x7e) || (k >= 0xa0 && k <= 0xff) {
        return Some(k);
    }
    if k & 0xff00_0000 == 0x0100_0000 {
        let cp = k & 0x00ff_ffff;
        return if cp >= 0x20 && cp <= 0x10ffff && !(cp >= 0xd800 && cp <= 0xdfff) { Some(cp) } else { None };
    }
    if k == 0xff80 {
        return Some(0x20);
    }
    if k >= 0xffaa && k <= 0xffb9 && k != 0xffac {
        // * + , - . / and the digits: the keypad's keysyms are their ASCII codes + 0xff80.
        return Some(k - 0xff80);
    }
    if k == 0xffbd {
        return Some(0x3d);
    }
    if k > 0xffff {
        return None;
    }
    let mut low = 0;
    let mut high = KEYSYM_UNICODE.len();
    while low < high {
        let mid = low + (high - low) / 2;
        let (sym, cp) = KEYSYM_UNICODE[mid];
        if (sym as u32) == k {
            return Some(cp as u32);
        }
        if (sym as u32) < k {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    None
}
