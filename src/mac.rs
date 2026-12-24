//! What a Mac asks for before Chromium starts. Chromium is a framework inside `The Bold Browser.app`, loaded by hand, and its other
//! processes are small applications of their own beside it (`bold Helper`), each with the same program as this. The
//! desktop speaks to a program through its application object, which Chromium wants to be of a kind it knows.

use std::cell::Cell;
use std::env;

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use cef::args::Args;
use cef::library_loader::LibraryLoader;
use cef::sandbox::Sandbox;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Policy, NSApplicationDelegate, NSEvent, NSMenuItem};
use objc2_foundation::{NSArray, NSURL};

use crate::glue::on_ui;
use crate::{agent, mcp, menu, window};

/// Chromium, for as long as this is kept. The later field is dropped last.
pub struct Chromium {
    _library: LibraryLoader,
    _sandbox: Option<Sandbox>,
}

/// Loads Chromium. One of its helper processes locks itself in the sandbox first; the main one makes the application,
/// with an icon in the Dock if it is to have a window.
pub fn load(args: &Args, window: bool) -> Result<Chromium, String> {
    let program = env::current_exe().map_err(|e| e.to_string())?;
    let helper = env::args().any(|a| a.starts_with("--type="));
    let frameworks = program.parent().map(|p| p.join(if helper { "../../.." } else { "../Frameworks" }));
    if !frameworks.is_some_and(|f| f.join("Chromium Embedded Framework.framework").is_dir()) {
        return Err("Chromium is not here: start The Bold Browser.app, which tools/mac.sh makes".into());
    }
    let sandbox = helper.then(|| {
        let mut sandbox = Sandbox::new();
        sandbox.initialize(args.as_main_args());
        sandbox
    });
    let library = LibraryLoader::new(&program, helper);
    if !library.load() {
        return Err("Chromium could not be loaded".into());
    }
    if !helper {
        // SAFETY: the first to ask for the application decides its kind, and nothing has asked yet.
        let _: Retained<NSApplication> = unsafe { msg_send![Application::class(), sharedApplication] };
        if !window { in_dock(false) }
    }
    Ok(Chromium { _library: library, _sandbox: sandbox })
}

/// Whether Bold is among the applications of the desktop, with an icon in the Dock and a menu. Without a window it
/// only reads for an agent, and is not. To be said before the window shows: it could not come forward otherwise.
pub fn in_dock(is: bool) {
    let Some(main) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(main).setActivationPolicy(if is { Policy::Regular } else { Policy::Accessory });
}

/// Puts the menu in its bar and listens to the Dock, once Chromium runs. The application does not keep what this returns: whoever calls must.
pub fn listen() -> Option<Retained<Dock>> {
    let main = MainThreadMarker::new()?;
    // SAFETY: a plain object's `init`.
    let dock: Retained<Dock> = unsafe { msg_send![super(Dock::alloc(main).set_ivars(())), init] };
    let app = NSApplication::sharedApplication(main);
    app.setDelegate(Some(ProtocolObject::from_ref(&*dock)));
    menu::put(main, &app);
    Some(dock)
}

define_class!(
    // SAFETY: an object may be extended, and this one has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct Dock;

    unsafe impl NSObjectProtocol for Dock {}

    unsafe impl NSApplicationDelegate for Dock {
        /// Its icon was pressed while it runs: the window may be hidden, or gone while an agent reads.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, visible: Bool) -> Bool {
            if !visible.as_bool() { on_ui(|| window::show(None)) }
            Bool::new(visible.as_bool())
        }

        /// A link in another program, or a page in the Finder. More than these, from another program, is refused.
        #[unsafe(method(application:openURLs:))]
        fn open(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            for url in urls.iter().filter_map(|u| u.absoluteString()).map(|u| u.to_string()) {
                if ["http:", "https:", "file:"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s))) {
                    on_ui(|| window::show(Some(url)));
                }
            }
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn restores_safely(&self, _app: &NSApplication) -> Bool {
            Bool::YES
        }
    }
);

define_class!(
    // SAFETY: made only to be extended, and this one has no `Drop`.
    #[unsafe(super(NSApplication))]
    #[ivars = Cell<bool>]
    struct Application;

    impl Application {
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            let before = self.ivars().replace(true);
            if !menu::takes(self, event) {
                // SAFETY: what it does without us.
                let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            }
            self.ivars().set(before);
        }

        /// An item of the menu that is a command of Bold's.
        #[unsafe(method(boldCommand:))]
        fn command(&self, item: &NSMenuItem) {
            let Some(what) = menu::chosen(item.tag()) else { return };
            // In front may be a window that a page opened, or DevTools: closing is meant for that one.
            if what.starts_with("close-") && window::in_popup() {
                if let Some(popup) = self.keyWindow() { popup.performClose(None) }
                return;
            }
            on_ui(move || window::asked(what));
        }

        /// Quit, from the menu, from the Dock or at logout. By itself it would end the process where it stands, with nothing saved.
        #[unsafe(method(terminate:))]
        fn terminate(&self, _sender: Option<&AnyObject>) {
            on_ui(|| {
                if window::is_open() { return window::quit() }
                mcp::hang_up();
                agent::quit_if_idle();
            });
        }
    }

    // Chromium asks whether an event is being handled, so as not to run its own loop inside of it.
    unsafe impl CrAppProtocol for Application {
        #[unsafe(method(isHandlingSendEvent))]
        unsafe fn is_handling_send_event(&self) -> Bool {
            Bool::new(self.ivars().get())
        }
    }

    unsafe impl CrAppControlProtocol for Application {
        #[unsafe(method(setHandlingSendEvent:))]
        unsafe fn set_handling_send_event(&self, handling: Bool) {
            self.ivars().set(handling.as_bool());
        }
    }

    unsafe impl CefAppProtocol for Application {}
);
