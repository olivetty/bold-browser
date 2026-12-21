// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The window tools as tools/list gives them (mcp/drive.rs does them): names, descriptions, arguments.
use super::*;

/// One tool: its name, title, description, its arguments (JSON Schema properties), those required, whether it
/// only reads, and whether it can undo what a person did.
struct Tool {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    properties: &'static str,
    required: &'static str,
    read_only: bool,
    destructive: bool,
}

const TOOLS: [Tool; 19] = [
    Tool {
        name: "window_list",
        title: "List lector's windows",
        about: "The lector windows open on this computer that an agent can drive, each with its process number and the tab in front. The other window_ tools act on the window used last, or the newest, unless their `window` names another.",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_tabs",
        title: "List the tabs",
        about: "Every tab of the window: its number (from 1), the front one marked with >, whether it loads, its title and address.",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_open",
        title: "Open an address",
        about: "Opens an address in a new tab in front (the default), in a new tab behind, or in the front tab, and waits for the page (30 s at most). Answers with the front tab's state.",
        properties: "\"url\":{\"type\":\"string\",\"description\":\"The address, starting with http:// or https://.\"},\"new_tab\":{\"type\":\"boolean\",\"default\":true,\"description\":\"Open it in a new tab; false loads it in the front tab.\"},\"background\":{\"type\":\"boolean\",\"default\":false,\"description\":\"With new_tab, leave the new tab behind and do not wait for it.\"}",
        required: "\"url\"",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_select",
        title: "Bring a tab to the front",
        about: "Brings tab `tab` (a number from window_tabs) to the front, as a click on it in the strip, and waits for its page. A tab left behind is freed and loads again when it comes back, where it was.",
        properties: "\"tab\":{\"type\":\"integer\",\"minimum\":1,\"description\":\"The tab's number, from 1.\"}",
        required: "\"tab\"",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_close",
        title: "Close a tab",
        about: "Closes tab `tab` (a number from window_tabs); Ctrl + Shift + T in the window brings it back. Answers with the tabs left.",
        properties: "\"tab\":{\"type\":\"integer\",\"minimum\":1,\"description\":\"The tab's number, from 1.\"}",
        required: "\"tab\"",
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "window_navigate",
        title: "Back, forward, reload or stop",
        about: "Goes back or forward in the front tab's history, reloads its page or stops its loading, and waits for the page.",
        properties: "\"action\":{\"type\":\"string\",\"enum\":[\"back\",\"forward\",\"reload\",\"stop\"]}",
        required: "\"action\"",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_read",
        title: "Read the front tab as Markdown",
        about: "The page in front as Markdown, as lector's Agent view shows it: with lector-web, the page after its scripts ran (what the person sees), with its links numbered and their addresses listed. A long page comes in parts, as with read. Follow a link with window_click and its number.",
        properties: "\"start\":{\"type\":\"integer\",\"minimum\":0,\"default\":0,\"description\":\"Where to begin, in characters: 0, or the start that the previous part named.\"},\"max_length\":{\"type\":\"integer\",\"minimum\":1000,\"maximum\":1000000,\"default\":40000,\"description\":\"The most characters to return.\"}",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_snapshot",
        title: "Number the page's elements",
        about: "Lists the elements of the page in front that an agent can act on (links, buttons, fields, boxes, menus), each with a number for window_click and window_type, its role, its name, and whether it is out of view. The numbers hold until the next snapshot or the next page. Needs lector-web (the WebKit view).",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_click",
        title: "Click an element or follow a link",
        about: "Clicks element `element` of the last window_snapshot (scrolled into view, then a press and release at its middle, as a person's click), or follows link `link` of window_read's Markdown. Says where the tab is after, whether a tab opened, and whether something else on top took the click.",
        properties: "\"element\":{\"type\":\"integer\",\"minimum\":1,\"description\":\"An element's number from window_snapshot.\"},\"button\":{\"type\":\"string\",\"enum\":[\"left\",\"middle\",\"right\"],\"description\":\"The mouse button, for an element; left if not given.\"},\"link\":{\"type\":\"integer\",\"minimum\":1,\"description\":\"A link's number from window_read.\"}",
        required: "",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_hover",
        title: "Hold the pointer over an element",
        about: "Moves the pointer over element `element` of the last window_snapshot (scrolled into view), as a person does before a click: menus open and previews start.",
        properties: "\"element\":{\"type\":\"integer\",\"minimum\":1,\"description\":\"An element's number from window_snapshot.\"}",
        required: "\"element\"",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_type",
        title: "Type into a field",
        about: "Types `text` into element `element` of the last window_snapshot (or the field that has the focus), in place of what it held, as typed text comes; with submit, presses Enter after.",
        properties: "\"text\":{\"type\":\"string\"},\"element\":{\"type\":\"integer\",\"minimum\":1,\"description\":\"A field's number from window_snapshot; the focused field if left out.\"},\"submit\":{\"type\":\"boolean\",\"default\":false,\"description\":\"Press Enter after.\"}",
        required: "\"text\"",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_press",
        title: "Press a key",
        about: "Presses a key in the page in front: Enter, Escape, Tab, Backspace, Delete, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp, PageDown, Home, End, Space, a character, or a combination as Control+a or Shift+Tab.",
        properties: "\"key\":{\"type\":\"string\"}",
        required: "\"key\"",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_scroll",
        title: "Scroll the page",
        about: "Scrolls the page in front down or up by `pixels`, or to its top or bottom. Says where it is after.",
        properties: "\"direction\":{\"type\":\"string\",\"enum\":[\"down\",\"up\",\"top\",\"bottom\"],\"default\":\"down\"},\"pixels\":{\"type\":\"integer\",\"minimum\":1,\"default\":600}",
        required: "",
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "window_screenshot",
        title: "Look at the page",
        about: "A picture of the page in front as it shows now (what is in view), as PNG, at most 1280 pixels wide. Needs lector-web.",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_eval",
        title: "Run a script in the page",
        about: "Runs `script` in the page in front as the body of an async function, and answers with what it returns, as JSON: `return document.title`. It can change the page. Needs lector-web.",
        properties: "\"script\":{\"type\":\"string\",\"description\":\"A function's body; return the value wanted.\"}",
        required: "\"script\"",
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "window_console",
        title: "The page's console",
        about: "The messages of the page in front's console (log, info, warn, error, debug) and its uncaught errors. The first call starts recording, for the pages that load after; reload to see a page's from its start. Needs lector-web.",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_network",
        title: "The page's requests",
        about: "The requests of the page in front since it began loading: status (or why it failed, ads and trackers blocked included), method, time, size, type and address. The first call starts recording; reload to see a page's from its start. Needs lector-web.",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_resources",
        title: "Memory and graphics memory",
        about: "What the window holds (its memory, its tabs), and with lector-web the memory of the helper and of each of its WebKit processes, the graphics card's memory each holds (NVIDIA), and which tabs are alive or asleep.",
        properties: "",
        required: "",
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "window_debug",
        title: "The debug panel",
        about: "The sections of the window's debug panel (F12) as text: Network (each page that came, how long it took), Console (what went wrong), Tabs (what each tab holds), Agent (what an agent gets of the front page); one, or all four.",
        properties: "\"section\":{\"type\":\"string\",\"enum\":[\"Network\",\"Console\",\"Tabs\",\"Agent\"]}",
        required: "",
        read_only: true,
        destructive: false,
    },
];

/// The window tools' entries for tools/list, each after a comma.
pub(crate) fn tool_entries() -> Vec<u8> {
    let mut b = Vec::new();
    let mut k = 0;
    while k < TOOLS.len() {
        let t = &TOOLS[k];
        b.extend_from_slice(b",{\"name\":");
        put_string(&mut b, t.name.as_bytes());
        b.extend_from_slice(b",\"title\":");
        put_string(&mut b, t.title.as_bytes());
        b.extend_from_slice(b",\"description\":");
        put_string(&mut b, t.about.as_bytes());
        let comma = if t.properties.is_empty() { "" } else { "," };
        b.extend_from_slice(
            format!(
                ",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{{}{}\"window\":{{\"type\":\"integer\",\"description\":\"A window's process number, from window_list; the window used last, or the newest, if left out.\"}}}},\"required\":[{}],\"additionalProperties\":false}},\"annotations\":{{\"title\":",
                t.properties, comma, t.required
            )
            .as_bytes(),
        );
        put_string(&mut b, t.title.as_bytes());
        b.extend_from_slice(
            format!(",\"readOnlyHint\":{},\"destructiveHint\":{},\"idempotentHint\":false,\"openWorldHint\":true}}}}", t.read_only, t.destructive).as_bytes(),
        );
        k += 1;
    }
    b
}
