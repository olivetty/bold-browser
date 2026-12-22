//! What the converter knows about HTML: which elements mean what, and which a person does not see.

use scraper::node::Element;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Paragraph,
    Break,
    Rule,
    Heading(u8),
    List { ordered: bool },
    Item,
    Quote,
    Pre,
    Code,
    Strong,
    Em,
    Link,
    Image,
    Table,
    Row,
    Cell,
    Button,
    Field,
    Select,
    Block,
    Other,
}

pub fn tag(e: &Element) -> Tag {
    match e.attr("role") {
        Some("button" | "tab" | "menuitem" | "switch") if e.name() != "a" || e.attr("href").is_none() => return Tag::Button,
        Some("textbox" | "searchbox" | "combobox") if !matches!(e.name(), "input" | "textarea" | "select") => return Tag::Field,
        _ => {}
    }
    match e.name() {
        "p" => Tag::Paragraph,
        "a" => Tag::Link,
        "br" => Tag::Break,
        "li" => Tag::Item,
        "td" | "th" => Tag::Cell,
        "tr" => Tag::Row,
        "b" | "strong" => Tag::Strong,
        "i" | "em" => Tag::Em,
        "code" | "kbd" | "samp" | "tt" => Tag::Code,
        "h1" => Tag::Heading(1),
        "h2" => Tag::Heading(2),
        "h3" => Tag::Heading(3),
        "h4" => Tag::Heading(4),
        "h5" => Tag::Heading(5),
        "h6" => Tag::Heading(6),
        "ul" | "menu" => Tag::List { ordered: false },
        "ol" => Tag::List { ordered: true },
        "img" => Tag::Image,
        "hr" => Tag::Rule,
        "pre" => Tag::Pre,
        "blockquote" => Tag::Quote,
        "table" => Tag::Table,
        "button" => Tag::Button,
        "input" => match e.attr("type").unwrap_or("text").to_ascii_lowercase().as_str() {
            "submit" | "button" | "reset" | "image" => Tag::Button,
            _ => Tag::Field,
        },
        "textarea" => Tag::Field,
        "select" => Tag::Select,
        "div" | "section" | "article" | "main" | "header" | "aside" | "figure" | "figcaption" | "address" | "details"
        | "summary" | "center" | "fieldset" | "legend" | "caption" | "dl" | "dt" | "dd" | "form" | "body" | "noscript"
        | "hgroup" | "search" | "nav" | "footer" => Tag::Block,
        _ => Tag::Other,
    }
}

/// Dropped with all it holds: never shown as text.
pub fn never_text(name: &str) -> bool {
    matches!(
        name,
        "head" | "script" | "style" | "template" | "svg" | "math" | "iframe" | "canvas" | "object" | "noembed" | "noframes" | "title" | "video" | "audio"
    )
}

/// Hidden from a person by the element itself. A live page's snapshot has already dropped what its style sheets hide.
pub fn hidden_by_itself(e: &Element) -> bool {
    if e.attr("hidden").is_some() || (e.name() == "dialog" && e.attr("open").is_none()) {
        return true;
    }
    if e.name() == "input" && e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("hidden")) {
        return true;
    }
    let Some(style) = e.attr("style") else { return false };
    style.split(';').any(|declaration| {
        let Some((name, value)) = declaration.split_once(':') else { return false };
        let value = value.to_ascii_lowercase().replace("!important", "");
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "display" => value == "none",
            "visibility" => value == "hidden",
            "opacity" | "font-size" => {
                let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
                digits.parse::<f32>() == Ok(0.0)
            }
            _ => false,
        }
    })
}

/// Characters a person does not see, and that can carry hidden instructions.
pub fn invisible(c: char) -> bool {
    let c = c as u32;
    (c < 0x20 && !matches!(c, 0x09 | 0x0A | 0x0D))
        || matches!(c, 0x7F..=0x9F | 0xAD | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xFEFF)
        || (0xE0000..=0xE007F).contains(&c)
}

pub fn white(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}' | '\u{a0}')
}

/// Text on one line, without invisible characters.
pub fn clean(text: &str) -> String {
    let seen: String = text.chars().filter(|&c| !invisible(c)).collect();
    seen.split(white).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}
