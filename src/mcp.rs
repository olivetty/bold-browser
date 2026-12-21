// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --mcp`: lector as a tool for AI agents, over the Model Context Protocol on standard input and output.
//!
//! The client (Claude Code, for one) starts lector and sends it JSON-RPC 2.0 messages, one a line; lector answers
//! each request on its own line and writes its log to standard error. It offers one tool, `read`: a web page as
//! Markdown. A long page comes in parts, and each part lists the addresses of the links its own text uses, so that
//! a part stands alone. The pages read last are kept, so the next part of a page is not fetched again. With
//! `--window-tools` it also offers the window_ tools, which drive lector's own windows (mcp/drive.rs,
//! docs/CONTROL.md).
//!
//! The protocol is the 2025-11-25 revision's (initialize, ping, tools/list, tools/call); a client of the
//! 2026-07-28 revision first asks `server/discover`, gets "method not found", and falls back to `initialize`, as
//! that revision says. docs/MCP.md has the sources.

use std::io::{Read, Write};
use std::time::Instant;

use crate::html::{push_num, push_utf8, utf8};
use crate::{fetch, Fetched};

/// The revision lector speaks, answered to a client that asks for one lector does not know.
const PROTOCOL: &[u8] = b"2025-11-25";

/// Revisions whose initialize, ping and tools messages are the same as far as lector uses them: a client asking
/// for one of them gets it back.
const KNOWN: [&[u8]; 4] = [b"2025-11-25", b"2025-06-18", b"2025-03-26", b"2024-11-05"];

const DEFAULT_LENGTH: usize = 40_000;
const MIN_LENGTH: usize = 1_000;
const MAX_LENGTH: usize = 1_000_000;
/// The pages kept for their next parts.
const KEPT: usize = 8;
/// A message longer than this is refused: no request of this protocol needs a tenth of it.
const LONGEST_LINE: usize = 8 << 20;

mod catalog;
mod drive;
mod json;
mod read;

use json::*;
use read::*;

// ---------------------------------------------------------------------------------------------------------------
// The tool.

fn tool_list(public_only: bool, window_tools: bool) -> Vec<u8> {
    let mut description = String::from(
        "Read a web page as Markdown: its text, headings, lists, tables and code, with the links numbered and their \
         addresses listed after the text. Menus, scripts, styles and hidden parts are left out, so a page costs far \
         fewer tokens than its HTML. No JavaScript is run. A long page comes in parts: a part that does not reach \
         the end says which start to ask for next, and lists the addresses of its own links.",
    );
    if public_only {
        description.push_str(" Only addresses on the public internet are read.");
    }
    let mut b = b"{\"tools\":[{\"name\":\"read\",\"title\":\"Read a web page\",\"description\":".to_vec();
    put_string(&mut b, description.as_bytes());
    b.extend_from_slice(
        format!(
            ",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{\
             \"url\":{{\"type\":\"string\",\"description\":\"The page's address, starting with http:// or https://.\"}},\
             \"start\":{{\"type\":\"integer\",\"minimum\":0,\"default\":0,\"description\":\"Where to begin, in characters of the page's text: 0 for the beginning, or the start that the previous part named.\"}},\
             \"max_length\":{{\"type\":\"integer\",\"minimum\":{},\"maximum\":{},\"default\":{},\"description\":\"The most characters to return, the listed links included.\"}}}},\
             \"required\":[\"url\"],\"additionalProperties\":false}},\
             \"annotations\":{{\"title\":\"Read a web page\",\"readOnlyHint\":true,\"destructiveHint\":false,\"idempotentHint\":true,\"openWorldHint\":true}}}}{}]}}",
            MIN_LENGTH,
            MAX_LENGTH,
            DEFAULT_LENGTH,
            if window_tools { String::from_utf8_lossy(&catalog::tool_entries()).into_owned() } else { String::new() }
        )
        .as_bytes(),
    );
    b
}

struct Server {
    public_only: bool,
    /// Whether the window_ tools are offered; the connections to windows, the last request's number, and the
    /// window used last (mcp/drive.rs).
    window_tools: bool,
    links: Vec<drive::Link>,
    asked: u64,
    last: u64,
    /// The pages read last, newest last: the address asked for, and the page.
    kept: Vec<(Vec<u8>, Fetched)>,
}

impl Server {
    /// The answer to one message, if it is a request.
    fn answer(&mut self, line: &[u8]) -> Option<Vec<u8>> {
        let a = space(line, 0);
        if a >= line.len() {
            return None;
        }
        let b = match value_end(line, a, 0) {
            Some(e) if space(line, e) == line.len() => e,
            _ => return Some(error(b"null", -32700, b"Parse error: a message must be one JSON value on one line")),
        };
        if line[a] != b'{' {
            return Some(error(b"null", -32600, b"Invalid Request: a message must be a JSON object (batches are not part of MCP since 2025-06-18)"));
        }
        let id: Option<&[u8]> = match member(line, a, b, b"id") {
            Some((x, y)) if line[x] == b'"' || line[x] == b'-' || (line[x] >= b'0' && line[x] <= b'9') => Some(&line[x..y]),
            Some(_) => return Some(error(b"null", -32600, b"Invalid Request: an id must be a string or a number")),
            None => None,
        };
        let method = match member(line, a, b, b"method") {
            Some((x, y)) => match string(line, x, y) {
                Some(m) => m,
                None => return id.map(|i| error(i, -32600, b"Invalid Request: method must be a string")),
            },
            // A response to a request of ours: lector sends none.
            None => return None,
        };
        let id = match id {
            Some(i) => i,
            // A notification (initialized, cancelled, ...): nothing to answer.
            None => return None,
        };
        let params = member(line, a, b, b"params");
        match method.as_slice() {
            b"initialize" => {
                let asked = match arg(line, params, b"protocolVersion") {
                    Arg::Text(t) => t,
                    _ => Vec::new(),
                };
                let mut version: &[u8] = PROTOCOL;
                let mut k = 0;
                while k < KNOWN.len() {
                    if asked.as_slice() == KNOWN[k] {
                        version = KNOWN[k];
                    }
                    k += 1;
                }
                eprintln!(
                    "lector: a client asked for MCP {} and gets {}",
                    String::from_utf8_lossy(&asked),
                    String::from_utf8_lossy(version)
                );
                let mut body = b"{\"protocolVersion\":".to_vec();
                put_string(&mut body, version);
                body.extend_from_slice(
                    b",\"capabilities\":{\"tools\":{\"listChanged\":false}},\
                      \"serverInfo\":{\"name\":\"lector\",\"title\":\"lector\",\"version\":\"0.1.0\",\
                      \"description\":\"A web reader for AI agents, written in Rattle: pages as Markdown\",\
                      \"websiteUrl\":\"https://github.com/olivetty/lector\"},\
                      \"instructions\":\"lector reads web pages as Markdown for you. Call read with a page's address; \
                      to follow a link, read the address listed for it. A long page comes in parts.\"}",
                );
                Some(result(id, &body))
            }
            b"ping" => Some(result(id, b"{}")),
            b"tools/list" => Some(result(id, &tool_list(self.public_only, self.window_tools))),
            b"tools/call" => {
                let name = match params.and_then(|(x, y)| member(line, x, y, b"name")) {
                    Some((x, y)) => string(line, x, y).unwrap_or_default(),
                    None => Vec::new(),
                };
                if self.window_tools && name.starts_with(b"window_") {
                    let arguments = params.and_then(|(x, y)| member(line, x, y, b"arguments"));
                    return Some(result(id, &self.drive(&name, line, arguments)));
                }
                if name.as_slice() != b"read" {
                    let mut m = b"Unknown tool: ".to_vec();
                    m.extend_from_slice(&name);
                    return Some(error(id, -32602, &m));
                }
                let arguments = params.and_then(|(x, y)| member(line, x, y, b"arguments"));
                let (text, failed) = self.read(line, arguments);
                Some(result(id, &tool_result(&text, failed)))
            }
            _ => {
                let mut m = b"Method not found: ".to_vec();
                m.extend_from_slice(&method);
                Some(error(id, -32601, &m))
            }
        }
    }
}

/// Serves MCP until standard input ends.
pub fn serve(public_only: bool, window_tools: bool) -> std::io::Result<()> {
    eprintln!(
        "lector: serving MCP on standard input and output{}{}",
        if public_only { "" } else { "; private addresses allowed" },
        if window_tools { "; the window_ tools drive lector's windows" } else { "" }
    );
    let mut server = Server { public_only, window_tools, links: Vec::new(), asked: 0, last: 0, kept: Vec::new() };
    let mut input = std::io::stdin();
    let mut output = std::io::stdout();
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut skipping = false;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&buffer[..n]);
        let mut from = 0;
        let mut i = 0;
        while i < pending.len() {
            if pending[i] == b'\n' {
                if !skipping {
                    let mut end = i;
                    if end > from && pending[end - 1] == b'\r' {
                        end -= 1;
                    }
                    if let Some(reply) = server.answer(&pending[from..end]) {
                        output.write_all(&reply)?;
                        output.write_all(b"\n")?;
                        output.flush()?;
                    }
                }
                skipping = false;
                from = i + 1;
            }
            i += 1;
        }
        pending.drain(..from);
        if pending.len() > LONGEST_LINE {
            output.write_all(&error(b"null", -32700, b"Parse error: the message is longer than 8 MB"))?;
            output.write_all(b"\n")?;
            output.flush()?;
            pending.clear();
            skipping = true;
        }
    }
    if !skipping {
        if let Some(reply) = server.answer(&pending) {
            output.write_all(&reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    eprintln!("lector: standard input ended; done");
    Ok(())
}
