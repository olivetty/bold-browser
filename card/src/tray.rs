//! lector's icon in the top bar while something plays, with a menu: the protocol that Ubuntu's GNOME, KDE and most other
//! desktops have for that (StatusNotifierItem). Where a desktop has none, there is only the card.

use std::sync::mpsc::Sender;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{MenuItem, OfflineReason, Status, ToolTip};

use crate::media::Now;
use crate::{Act, Event};

pub struct Icon {
    /// Not seen while nothing plays.
    now: Option<Now>,
    tell: Sender<Event>,
}

impl Icon {
    /// Shows it. `None` where the desktop has no place for it.
    pub fn show(now: &Now, tell: &Sender<Event>) -> Option<Handle<Icon>> {
        // It comes by itself when the desktop's place for it appears later, or again.
        let icon = Icon { now: Some(now.clone()), tell: tell.clone() };
        icon.assume_sni_available(true).spawn().inspect_err(|e| eprintln!("lector-card: no icon in the top bar: {e}")).ok()
    }

    pub fn change(&mut self, now: &Option<Now>) {
        self.now.clone_from(now);
    }

    fn item(&self, label: &str, icon: &str, act: Act) -> MenuItem<Icon> {
        StandardItem { label: label.into(), icon_name: icon.into(), activate: Box::new(move |icon: &mut Icon| { let _ = icon.tell.send(Event::Act(act)); }), ..Default::default() }.into()
    }
}

impl ksni::Tray for Icon {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "lector".into()
    }
    fn title(&self) -> String {
        "lector".into()
    }
    fn icon_name(&self) -> String {
        "lector".into()
    }
    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: self.now.as_ref().map(|n| n.title.clone()).unwrap_or_default(), ..Default::default() }
    }
    fn status(&self) -> Status {
        if self.now.is_some() { Status::Active } else { Status::Passive }
    }
    fn watcher_offline(&self, _reason: OfflineReason) -> bool {
        true
    }
    fn menu(&self) -> Vec<MenuItem<Icon>> {
        let Some(now) = &self.now else { return Vec::new() };
        // An underscore marks a key of the menu; two are one.
        let mut title: String = now.title.chars().take(48).collect();
        if title.len() < now.title.len() { title.push('…') }
        let mut menu = vec![self.item(&title.replace('_', "__"), "", Act::Home), MenuItem::Separator];
        menu.push(if now.playing { self.item("Pause", "media-playback-pause-symbolic", Act::Play) } else { self.item("Play", "media-playback-start-symbolic", Act::Play) });
        if now.next { menu.push(self.item("Next", "media-skip-forward-symbolic", Act::Next)) }
        if now.previous { menu.push(self.item("Previous", "media-skip-backward-symbolic", Act::Previous)) }
        menu.extend([MenuItem::Separator, self.item("Close lector", "window-close-symbolic", Act::Quit)]);
        menu
    }
}
