// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The error of Rattle's zlib that gzip.rs looks at, for cargo-fuzz only.

pub enum Error {
    TooSmall,
    Invalid,
}
