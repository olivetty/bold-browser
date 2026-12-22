//! The card's window. It is an X11 window that no window manager touches (override redirect), on Wayland too, through
//! XWayland: only so can a program choose its place there, stay above the others, and never take the keyboard.

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;

use tiny_skia::Pixmap;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event as X;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::Event;

type Try<T> = Result<T, Box<dyn std::error::Error>>;

pub enum Mouse {
    /// Over this point of the window, or gone.
    At(Option<(f32, f32)>),
    Down,
    Up,
    /// The wheel, up or down.
    Wheel(bool),
}

pub struct Screen {
    x: Arc<RustConnection>,
    root: Window,
    window: Window,
    gc: Gcontext,
    place: (i32, i32, u16, u16),
    /// How many of the screen's pixels are one of ours.
    pub scale: f32,
}

fn number(x: &RustConnection, root: Window, name: &str) -> Try<Vec<u32>> {
    let atom = x.intern_atom(true, name.as_bytes())?.reply()?.atom;
    if atom == 0 { return Ok(Vec::new()) }
    let said = x.get_property(false, root, atom, AtomEnum::CARDINAL, 0, 256)?.reply()?;
    Ok(said.value32().map(|v| v.collect()).unwrap_or_default())
}

impl Screen {
    pub fn new(tell: Sender<Event>) -> Try<Screen> {
        let (x, at) = x11rb::connect(None)?;
        let x = Arc::new(x);
        let screen = &x.setup().roots[at];
        let root = screen.root;
        // See-through, for its round corners and its shadow.
        let visual = screen.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| &d.visuals).find(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xff0000).ok_or("no see-through windows")?.visual_id;
        let (window, colors, gc) = (x.generate_id()?, x.generate_id()?, x.generate_id()?);
        x.create_colormap(ColormapAlloc::NONE, colors, root, visual)?;
        let events = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW | EventMask::ENTER_WINDOW | EventMask::EXPOSURE;
        let how = CreateWindowAux::new().override_redirect(1).colormap(colors).border_pixel(0).background_pixel(0).event_mask(events);
        x.create_window(32, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, visual, &how)?.check()?;
        x.create_gc(gc, window, &CreateGCAux::new())?.check()?;
        x.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, b"lector-card")?;
        x.change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, AtomEnum::STRING, b"lector-card\0lector-card\0")?;
        // The work area changes with the desktop's panels, and with its screens.
        x.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
        x.randr_select_input(root, x11rb::protocol::randr::NotifyMask::SCREEN_CHANGE)?;
        x.flush()?;
        let mut made = Screen { x, root, window, gc, place: (0, 0, 1, 1), scale: 1.0 };
        made.scale = made.find_scale();
        made.listen(tell);
        Ok(made)
    }

    fn listen(&self, tell: Sender<Event>) {
        let (x, root) = (self.x.clone(), self.root);
        thread::spawn(move || {
            while let Ok(event) = x.wait_for_event() {
                let said = match event {
                    X::MotionNotify(e) => Event::Mouse(Mouse::At(Some((e.event_x.into(), e.event_y.into())))),
                    X::EnterNotify(e) => Event::Mouse(Mouse::At(Some((e.event_x.into(), e.event_y.into())))),
                    X::LeaveNotify(e) if e.mode == NotifyMode::NORMAL => Event::Mouse(Mouse::At(None)),
                    X::ButtonPress(e) if e.detail == 1 => Event::Mouse(Mouse::Down),
                    X::ButtonPress(e) if matches!(e.detail, 4 | 5) => Event::Mouse(Mouse::Wheel(e.detail == 4)),
                    X::ButtonRelease(e) if e.detail == 1 => Event::Mouse(Mouse::Up),
                    X::Expose(_) => Event::Draw,
                    X::PropertyNotify(e) if e.window == root => Event::Place,
                    X::RandrScreenChangeNotify(_) => Event::Place,
                    _ => continue,
                };
                if tell.send(said).is_err() { break }
            }
        });
    }

    fn find_scale(&self) -> f32 {
        let all = self.x.get_property(false, self.root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 65536).ok().and_then(|c| c.reply().ok()).map(|r| r.value).unwrap_or_default();
        let dpi = String::from_utf8_lossy(&all).lines().find_map(|l| l.strip_prefix("Xft.dpi:")?.trim().parse::<f32>().ok());
        dpi.map_or(1.0, |d| (d / 96.0).clamp(1.0, 4.0))
    }

    /// The part of the main screen that no panel takes: x, y, width, height.
    fn area(&self) -> Try<[i32; 4]> {
        let monitors = self.x.randr_get_monitors(self.root, true)?.reply()?.monitors;
        let main = monitors.iter().find(|m| m.primary).or(monitors.first()).ok_or("no screen")?;
        let main = [main.x.into(), main.y.into(), main.width.into(), main.height.into()];
        let desktop = number(&self.x, self.root, "_NET_CURRENT_DESKTOP")?.first().copied().unwrap_or(0);
        // GNOME tells it for each screen; the others for all of them as one, where the panels of the main one may be lost.
        let mut areas = number(&self.x, self.root, &format!("_GTK_WORKAREAS_D{desktop}"))?;
        if areas.is_empty() { areas = number(&self.x, self.root, "_NET_WORKAREA")? }
        let both = areas.chunks_exact(4).map(|a| {
            let a: Vec<i32> = a.iter().map(|v| *v as i32).collect();
            let (x, y) = (a[0].max(main[0]), a[1].max(main[1]));
            [x, y, (a[0] + a[2]).min(main[0] + main[2]) - x, (a[1] + a[3]).min(main[1] + main[3]) - y]
        });
        Ok(both.filter(|a| a[2] > 0 && a[3] > 0).max_by_key(|a| a[2] as i64 * a[3] as i64).unwrap_or(main))
    }

    /// Shows a picture of the card, with its shadow around it, so that the card itself is `gap` away from the corner.
    pub fn draw(&mut self, picture: &Pixmap, shadow: f32, gap: f32) -> Try<()> {
        let (w, h) = (picture.width(), picture.height());
        let [x, y, width, height] = self.area()?;
        let out = ((shadow - gap) * self.scale).round() as i32;
        let place = (x + width - w as i32 + out, y + height - h as i32 + out, w as u16, h as u16);
        if place != self.place {
            let how = ConfigureWindowAux::new().x(place.0).y(place.1).width(u32::from(place.2)).height(u32::from(place.3));
            self.x.configure_window(self.window, &how)?;
            // The shadow lets clicks through.
            let edge = (shadow * self.scale).round() as i16;
            let card = Rectangle { x: edge, y: edge, width: place.2 - 2 * edge as u16, height: place.3 - 2 * edge as u16 };
            self.x.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, self.window, 0, 0, &[card])?;
            self.place = place;
        }
        self.x.map_window(self.window)?;
        // Ours is RGBA, the screen's is BGRA.
        let mut bytes = picture.data().to_vec();
        bytes.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        self.x.put_image(ImageFormat::Z_PIXMAP, self.window, self.gc, place.2, place.3, 0, 0, 0, 32, &bytes)?;
        // Waits for the screen: pictures do not pile up before it.
        self.x.sync()?;
        Ok(())
    }

    /// Above windows of its own kind that came later.
    pub fn raise(&self) {
        let _ = self.x.configure_window(self.window, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    }

    pub fn hide(&self) {
        let _ = self.x.unmap_window(self.window);
        let _ = self.x.flush();
    }
}
