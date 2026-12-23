//! The card's window on a Mac: a panel above the others, on every desktop and beside a full screen, that never takes the
//! keyboard. The system wants all of it on the first thread, which it keeps for itself; the card lives on another.

use std::cell::RefCell;
use std::error::Error;
use std::sync::mpsc::Sender;
use std::{process, thread};

use dispatch2::run_on_main;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_core_foundation::CFData;
use objc2_core_graphics::{CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};
use tiny_skia::Pixmap;

use crate::draw::SHADOW;
use crate::{Event, Mouse};

/// How far a finger goes on the trackpad for one step of a wheel.
const NOTCH: f64 = 12.0;

type Try<T> = Result<T, Box<dyn Error>>;

pub struct Screen {
    /// How many of the screen's pixels are one of ours.
    pub scale: f32,
}

thread_local!(static PANEL: RefCell<Option<Retained<NSPanel>>> = const { RefCell::new(None) });

/// Gives the first thread to the system, and runs the card on another.
pub fn run(work: fn()) {
    let Some(main) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    thread::spawn(move || {
        work();
        process::exit(0);
    });
    app.run();
}

/// The screen with the menu bar: the part of it that the bar and the Dock leave, and its scale.
fn area(main: MainThreadMarker) -> Option<(NSRect, f64)> {
    NSScreen::screens(main).firstObject().map(|s| (s.visibleFrame(), s.backingScaleFactor()))
}

fn with_panel(work: impl FnOnce(&NSPanel)) {
    PANEL.with_borrow(|p| if let Some(panel) = p { work(panel) });
}

impl Screen {
    pub fn new(tell: Sender<Event>) -> Try<Screen> {
        let scale = run_on_main(move |main| {
            let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
            let panel = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(main), NSRect::ZERO, style, NSBackingStoreType::Buffered, false);
            // SAFETY: it is kept here, and closing it must not free it.
            unsafe { panel.setReleasedWhenClosed(false) };
            panel.setLevel(NSStatusWindowLevel);
            panel.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
            panel.setHidesOnDeactivate(false);
            panel.setOpaque(false);
            panel.setBackgroundColor(Some(&NSColor::clearColor()));
            panel.setTitle(&objc2_foundation::NSString::from_str("lector-card"));
            panel.setContentView(Some(&Card::new(main, tell)));
            PANEL.set(Some(panel));
            area(main).map(|(_, scale)| scale)
        });
        Ok(Screen { scale: scale.ok_or("no screen")? as f32 })
    }

    /// Shows a picture of the card, `gap` away from the corner. The shadow drawn around it is cut off: here the system makes one.
    pub fn draw(&mut self, picture: &Pixmap, shadow: f32, gap: f32) -> Try<()> {
        let edge = (shadow * self.scale).round() as usize;
        let (across, down) = (picture.width() as usize, picture.height() as usize);
        let (w, h) = (across.saturating_sub(2 * edge), down.saturating_sub(2 * edge));
        if w == 0 || h == 0 { return Err("nothing to draw".into()) }
        let mut bytes = Vec::with_capacity(w * h * 4);
        picture.data().chunks_exact(across * 4).skip(edge).take(h).for_each(|row| bytes.extend_from_slice(&row[edge * 4..(edge + w) * 4]));
        // While it comes and goes it is paler, and a shadow would come before it.
        let whole = bytes[(h / 2 * w + w / 2) * 4 + 3] == 255;
        let scale = f64::from(self.scale);
        let now = run_on_main(move |main| {
            let (area, now) = area(main)?;
            let size = NSSize::new(w as f64 / scale, h as f64 / scale);
            let place = NSPoint::new(area.origin.x + area.size.width - size.width - f64::from(gap), area.origin.y + f64::from(gap));
            let image = image(&bytes, w, h)?;
            with_panel(|panel| {
                let moved = panel.frame() != NSRect::new(place, size);
                if moved { panel.setFrame_display(NSRect::new(place, size), false) }
                if let Some(layer) = panel.contentView().and_then(|v| v.layer()) {
                    layer.setContentsScale(scale);
                    // SAFETY: an image is one of the things that a layer shows.
                    unsafe { layer.setContents(Some(image.as_ref())) };
                }
                if moved || panel.hasShadow() != whole {
                    panel.setHasShadow(whole);
                    panel.invalidateShadow();
                }
                if !panel.isVisible() { panel.orderFrontRegardless() }
            });
            Some(now)
        });
        // The card may now be on another screen.
        self.scale = now.ok_or("no screen")? as f32;
        Ok(())
    }

    /// Above windows of its own kind that came later: it is, each time it is shown.
    pub fn raise(&self) {}

    pub fn hide(&self) {
        run_on_main(|_| with_panel(|panel| panel.orderOut(None)));
    }
}

fn image(bytes: &[u8], w: usize, h: usize) -> Option<objc2_core_foundation::CFRetained<CGImage>> {
    let provider = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(bytes)))?;
    let colors = CGColorSpace::new_device_rgb()?;
    let how = CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0);
    // SAFETY: `bytes` has `h` rows of `w` times four, and no decoding is asked for.
    unsafe { CGImage::new(w, h, 8, 32, w * 4, Some(&colors), how, Some(&provider), std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault) }
}

struct Hands {
    tell: Sender<Event>,
    /// What the fingers have gone since the last step.
    rolled: RefCell<f64>,
}

define_class!(
    // SAFETY: a view may be extended, and this one has no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Hands]
    struct Card;

    unsafe impl NSObjectProtocol for Card {}

    impl Card {
        /// From the top, as the card is drawn.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
        /// Its program is never in front: a click is meant for the card all the same.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(mouseMoved:))]
        fn moved(&self, event: &NSEvent) {
            self.at(event);
        }
        #[unsafe(method(mouseEntered:))]
        fn entered(&self, event: &NSEvent) {
            self.at(event);
        }
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            self.at(event);
        }
        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.say(Mouse::At(None));
        }
        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            self.at(event);
            self.say(Mouse::Down);
        }
        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            self.at(event);
            self.say(Mouse::Up);
        }
        #[unsafe(method(scrollWheel:))]
        fn rolled(&self, event: &NSEvent) {
            // Fingers that go up make it louder, whichever way the person has pages go.
            let by = event.scrollingDeltaY() * if event.isDirectionInvertedFromDevice() { -1.0 } else { 1.0 };
            if !event.hasPreciseScrollingDeltas() {
                if by != 0.0 { self.say(Mouse::Wheel(by > 0.0)) }
                return;
            }
            // What rolls on after the fingers are gone is not theirs.
            if event.momentumPhase() != NSEventPhase::None { return }
            let mut rolled = self.ivars().rolled.borrow_mut();
            *rolled += by;
            while rolled.abs() >= NOTCH {
                self.say(Mouse::Wheel(*rolled > 0.0));
                *rolled -= NOTCH.copysign(*rolled);
            }
        }
    }
);

impl Card {
    fn new(main: MainThreadMarker, tell: Sender<Event>) -> Retained<Card> {
        let made = Card::alloc(main).set_ivars(Hands { tell, rolled: RefCell::new(0.0) });
        // SAFETY: a view's own `init`.
        let card: Retained<Card> = unsafe { msg_send![super(made), init] };
        card.setWantsLayer(true);
        let when = NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view is the one that is told, and answers all of these.
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(<NSTrackingArea as objc2::AnyThread>::alloc(), NSRect::ZERO, when, Some(&card), None) };
        card.addTrackingArea(&area);
        card
    }

    /// In pixels, with the shadow that was cut off, as the card counts.
    fn at(&self, event: &NSEvent) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let scale = self.window().map_or(1.0, |w| w.backingScaleFactor()) as f32;
        self.say(Mouse::At(Some(((at.x as f32 + SHADOW) * scale, (at.y as f32 + SHADOW) * scale))));
    }

    fn say(&self, mouse: Mouse) {
        let _ = self.ivars().tell.send(Event::Mouse(mouse));
    }
}
