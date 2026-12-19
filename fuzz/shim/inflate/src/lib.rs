// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Rattle's `inflate::inflate` as gzip.rs calls it, made with miniz_oxide, for cargo-fuzz only: raw DEFLATE from
//! `input` into `out`, giving the bytes written and the bytes of input used; TooSmall when `out` fills first.

use miniz_oxide::inflate::core::{decompress, inflate_flags, DecompressorOxide};
use miniz_oxide::inflate::TINFLStatus;

pub fn inflate(input: &[u8], out: &mut [u8]) -> Result<(usize, usize), common::Error> {
    let mut state = DecompressorOxide::new();
    let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let (status, used, written) = decompress(&mut state, input, out, 0, flags);
    match status {
        TINFLStatus::Done => Ok((written, used)),
        TINFLStatus::HasMoreOutput => Err(common::Error::TooSmall),
        _ => Err(common::Error::Invalid),
    }
}
