//! The menu bar of a Mac. The keys with Cmd come from it, also Copy and Paste: a Mac's program has only those that its
//! menu lists. The names of keys that Bold shows a person are taken from here too.

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags as Held, NSEventType, NSMenu, NSMenuItem};
use objc2_foundation::NSString;

/// The name, the keys, and what it does: a command of `window::command`, or, with a colon at its end, what the system
/// itself asks of a window or a page. With no name it is not shown, and only its keys work; with nothing it is a line.
type Item = (&'static str, &'static str, &'static str);

const LINE: Item = ("", "", "");

const MENUS: [(&str, &[Item]); 6] = [
    ("Bold", &[
        ("About The Bold Browser", "", "orderFrontStandardAboutPanel:"), LINE,
        ("Hide Bold", "⌘H", "hide:"), ("Hide Others", "⌥⌘H", "hideOtherApplications:"), ("Show All", "", "unhideAllApplications:"), LINE,
        ("Quit Bold", "⌘Q", "terminate:"),
    ]),
    ("File", &[
        ("New Tab", "⌘T", "new"), ("Reopen Closed Tab", "⇧⌘T", "reopen"), ("Open Address…", "⌘L", "address"), LINE,
        ("Close Tab", "⌘W", "close-front"), ("Close Window", "⇧⌘W", "close-window"), LINE,
        ("Print…", "⌘P", "print"),
    ]),
    ("Edit", &[
        ("Undo", "⌘Z", "undo:"), ("Redo", "⇧⌘Z", "redo:"), LINE,
        ("Cut", "⌘X", "cut:"), ("Copy", "⌘C", "copy:"), ("Paste", "⌘V", "paste:"), ("Paste as Plain Text", "⇧⌘V", "pasteAndMatchStyle:"),
        ("Select All", "⌘A", "selectAll:"), LINE,
        ("Find in Page…", "⌘F", "find-open"),
    ]),
    ("View", &[
        ("Reload", "⌘R", "reload"), ("Reload without Cache", "⇧⌘R", "reload-all"), LINE,
        ("Zoom In", "⌘+", "larger"), ("", "⌘=", "larger"), ("Zoom Out", "⌘-", "smaller"), ("Actual Size", "⌘0", "size"), LINE,
        ("Agent View", "⌘U", "reader"), ("Measurements", "F12", "stats"), ("Developer Tools", "⌥⌘I", "tools"), LINE,
        ("Full Screen", "⌃⌘F", "fullscreen"),
    ]),
    ("History", &[
        ("Back", "⌘[", "back"), ("Forward", "⌘]", "forward"), LINE,
        ("Show History", "⌘Y", "history"),
    ]),
    ("Window", &[
        ("Minimize", "⌘M", "performMiniaturize:"), ("Zoom", "", "performZoom:"), LINE,
        ("Next Tab", "⌃⇥", "next"), ("Previous Tab", "⌃⇧⇥", "before"), ("", "⌘}", "next"), ("", "⌘{", "before"),
        ("", "⌘1", "1"), ("", "⌘2", "2"), ("", "⌘3", "3"), ("", "⌘4", "4"), ("", "⌘5", "5"), ("", "⌘6", "6"), ("", "⌘7", "7"), ("", "⌘8", "8"), ("", "⌘9", "last"),
    ]),
];

/// All of them, in the order of their tags.
fn items() -> impl Iterator<Item = &'static Item> {
    MENUS.iter().flat_map(|(_, items)| items.iter())
}

/// What the item with this tag does.
pub fn chosen(tag: isize) -> Option<&'static str> {
    items().nth(usize::try_from(tag).ok()?).map(|(_, _, what)| *what)
}

/// The keys of a command, as a Mac writes them.
pub fn keys(command: &str) -> &'static str {
    let command = if command == "quit" { "terminate:" } else { command };
    items().find(|(name, _, what)| *what == command && !name.is_empty()).map_or("", |(_, keys, _)| keys)
}

/// `⇧⌘T` as AppKit wants it: the key, and what is held with it.
fn read(keys: &str) -> (String, Held) {
    let mut held = Held::empty();
    let key = keys.trim_start_matches(|c| {
        let flag = match c { '⌃' => Held::Control, '⌥' => Held::Option, '⇧' => Held::Shift, '⌘' => Held::Command, _ => return false };
        held |= flag;
        true
    });
    let key = match key {
        "⇥" => "\t".into(),
        "F12" => "\u{F70F}".into(),
        key => key.to_lowercase(),
    };
    (key, held)
}

fn made(main: MainThreadMarker, tag: usize, &(name, keys, what): &Item) -> Retained<NSMenuItem> {
    if what.is_empty() { return NSMenuItem::separatorItem(main) }
    let action = if what.ends_with(':') { Sel::register(&std::ffi::CString::new(what).unwrap_or_default()) } else { sel!(boldCommand:) };
    let (key, held) = read(keys);
    // SAFETY: each is an action, which takes the item alone. Whoever is in front answers it, and `mac::Application` ours.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(main), &NSString::from_str(name), Some(action), &NSString::from_str(&key))
    };
    item.setKeyEquivalentModifierMask(held);
    item.setTag(tag as isize);
    if name.is_empty() {
        item.setHidden(true);
        item.setAllowsKeyEquivalentWhenHidden(true);
    }
    item
}

pub fn put(main: MainThreadMarker, app: &NSApplication) {
    let bar = NSMenu::new(main);
    let mut tags = 0..;
    for (name, items) in MENUS {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(main), &NSString::from_str(name));
        for (item, tag) in items.iter().zip(&mut tags) { menu.addItem(&made(main, tag, item)) }
        let holder = NSMenuItem::new(main);
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
        // The system adds to it the windows that are open, and where to put them.
        if name == "Window" { app.setWindowsMenu(Some(&menu)) }
    }
    app.setMainMenu(Some(&bar));
}

/// Gives the menu a key before the window has it: Chromium takes some, such as Cmd+1, for commands of Chrome's, and does
/// nothing. Not those of the Edit menu, on which a page has the first word.
pub fn takes(app: &NSApplication, event: &NSEvent) -> bool {
    if event.r#type() != NSEventType::KeyDown || !event.modifierFlags().intersects(Held::Command | Held::Control) { return false }
    let menus = app.mainMenu().map(|bar| bar.itemArray()).into_iter().flatten().filter_map(|holder| holder.submenu());
    menus.filter(|menu| menu.title().to_string() != "Edit").any(|menu| menu.performKeyEquivalent(event))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_and_are_each_one_command() {
        assert_eq!(read("⇧⌘T"), ("t".into(), Held::Shift | Held::Command));
        assert_eq!(read("⌃⇥"), ("\t".into(), Held::Control));
        assert_eq!((keys("new"), keys("quit"), keys("larger"), keys("share")), ("⌘T", "⌘Q", "⌘+", ""));
        let mut all: Vec<&str> = items().map(|(_, keys, _)| *keys).filter(|k| !k.is_empty()).collect();
        let many = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), many);
    }

    #[test]
    fn a_tag_finds_its_command() {
        for (tag, (_, _, what)) in items().enumerate() { assert_eq!(chosen(tag as isize), Some(*what)) }
        assert_eq!((chosen(-1), chosen(1000)), (None, None));
    }
}
