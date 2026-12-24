//! A window that a page opened, such as a sign-in, or DevTools: under Bold's name, with the title of its page.
//! CEF's own has neither.

use std::cell::RefCell;
use std::rc::Rc;

use cef::*;

use super::{activated, named, style};
use crate::glue::string;

type Held = Rc<RefCell<Option<BrowserView>>>;

wrap_window_delegate! {
    struct Popup {
        view: Held,
        tools: bool,
    }
    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 800, height: 640 }
        }
    }
    impl PanelDelegate {}
    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let (Some(window), Some(view)) = (window, self.view.borrow().clone()) else { return };
            window.set_title(Some(&string("The Bold Browser")));
            window.set_to_fill_layout();
            window.add_child_view(Some(&mut View::from(&view)));
            window.show();
            View::from(&view).request_focus();
        }
        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            let id = self.view.take().and_then(|v| v.browser()).map_or(-1, |b| b.identifier());
            activated(id, false);
        }
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn can_maximize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn can_minimize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            let host = self.view.borrow().as_ref().and_then(|v| v.browser()).and_then(|b| b.host());
            host.is_none_or(|h| h.try_close_browser() != 0) as i32
        }
        fn on_window_activation_changed(&self, _window: Option<&mut Window>, active: i32) {
            let id = self.view.borrow().as_ref().and_then(|v| v.browser()).map_or(-1, |b| b.identifier());
            activated(id, active != 0);
        }
        fn window_runtime_style(&self) -> RuntimeStyle {
            style(self.tools)
        }
        fn linux_window_properties(&self, _window: Option<&mut Window>, properties: Option<&mut LinuxWindowProperties>) -> i32 {
            named(properties)
        }
    }
}

pub fn show(view: &BrowserView, tools: bool) {
    window_create_top_level(Some(&mut Popup::new(Rc::new(RefCell::new(Some(view.clone()))), tools)));
}

pub fn popup_titled(browser: &mut Browser, title: &str) {
    if let Some(window) = browser_view_get_for_browser(Some(browser)).and_then(|v| View::from(&v).window()) {
        window.set_title(Some(&string(title)));
    }
}
