//! What a browser tells us: one CEF client for each, that knows whose it is and passes the news on.

use cef::*;

use crate::glue::{on_ui, owned, string, text};
use crate::{address, agent, devtools, shields, window};

/// Whose browser it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The toolbar, a page of ours.
    Bar,
    /// The Agent view of a tab, a page of ours.
    Reader(u32),
    /// A tab with the history, a page of ours.
    History(u32),
    /// The page of a tab.
    Page(u32),
    /// A window that a page opened, such as a sign-in.
    Popup,
    /// An agent's page, which nobody sees.
    Hidden { allow_private: bool },
}

impl Role {
    /// Our own pages, the only ones whose words are commands.
    fn ours(self) -> bool {
        matches!(self, Role::Bar | Role::Reader(_) | Role::History(_))
    }
}

const OPEN_LINK: i32 = 26500;
const COPY_LINK: i32 = 26501;
const MINI: i32 = 26502;
const VIEW_SOURCE: i32 = 132;

fn id(browser: Option<&mut Browser>) -> i32 {
    browser.map(|b| b.identifier()).unwrap_or(0)
}

wrap_life_span_handler! {
    struct Life { role: Role }
    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            devtools::attach(browser);
            window::created(self.role, browser);
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let id = id(browser);
            devtools::detach(id);
            shields::forget(id);
            agent::closed(id);
        }
        fn on_before_popup(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _id: i32, url: Option<&CefString>, _name: Option<&CefString>,
            how: WindowOpenDisposition, _gesture: i32, _features: Option<&PopupFeatures>, _info: Option<&mut WindowInfo>, client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>, _extra: Option<&mut Option<DictionaryValue>>, _no_js: Option<&mut i32>) -> i32 {
            let url = text(url);
            match self.role {
                Role::Hidden { .. } => agent::popup(id(browser), url),
                // A window of its own, that can talk to the page that opened it: sign-ins need that.
                _ if how == WindowOpenDisposition::NEW_POPUP => {
                    if let Some(client) = client { *client = Some(self::client(Role::Popup)) }
                    return 0;
                }
                _ => {
                    let front = how != WindowOpenDisposition::NEW_BACKGROUND_TAB;
                    on_ui(move || window::open(&url, front));
                }
            }
            1
        }
    }
}

wrap_load_handler! {
    struct Load { role: Role }
    impl LoadHandler {
        fn on_loading_state_change(&self, browser: Option<&mut Browser>, loading: i32, back: i32, forward: i32) {
            match self.role {
                Role::Page(tab) => window::loading(tab, loading != 0, back != 0, forward != 0),
                Role::Bar | Role::Reader(_) | Role::History(_) if loading == 0 => window::ready(self.role),
                Role::Hidden { .. } => agent::loading(id(browser), loading != 0),
                _ => {}
            }
        }
        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _how: TransitionType) {
            let Some(frame) = frame.filter(|_| !self.role.ours()) else { return };
            if let (Role::Page(tab), true) = (self.role, frame.is_main() != 0) { window::started(tab) }
            let url = owned(frame.url());
            // The page itself had its script before it began (`before_page`); a frame gets it as early as it can.
            if let Some(script) = (frame.is_main() == 0).then(|| shields::script(&url)).flatten() {
                frame.execute_java_script(Some(&string(&script)), None, 0);
            }
            if let Some(style) = shields::style(&url) {
                frame.execute_java_script(Some(&string(&shields::add_style(&style))), None, 0);
            }
        }
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, status: i32) {
            if frame.is_none_or(|f| f.is_main() == 0) { return }
            let browser = id(browser);
            if !self.role.ours() { shields::hide_named(browser) }
            match self.role {
                Role::Page(tab) => window::loaded(tab),
                Role::Hidden { .. } => agent::status(browser, status),
                _ => {}
            }
        }
        fn on_load_error(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, error: Errorcode, message: Option<&CefString>, url: Option<&CefString>) {
            let Some(frame) = frame.filter(|f| f.is_main() != 0) else { return };
            // Another load took its place: nothing went wrong.
            if error == Errorcode::from(sys::cef_errorcode_t::ERR_ABORTED) { return }
            let (message, url) = (text(message), text(url));
            match self.role {
                Role::Hidden { .. } => agent::failed(id(browser), &message),
                Role::Page(_) | Role::Popup => window::show_error(self.role, frame, &message, &url),
                _ => {}
            }
        }
    }
}

wrap_display_handler! {
    struct Show { role: Role }
    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            match (self.role, browser) {
                (Role::Page(tab), _) => window::titled(tab, text(title)),
                (Role::Popup, Some(browser)) => window::popup_titled(browser, &text(title)),
                _ => {}
            }
        }
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            if let Role::Page(tab) = self.role && frame.is_some_and(|f| f.is_main() != 0) { window::moved(tab, text(url)) }
        }
        fn on_favicon_urlchange(&self, _browser: Option<&mut Browser>, icons: Option<&mut CefStringList>) {
            let Role::Page(tab) = self.role else { return };
            let icon = icons.and_then(|l| std::mem::take(l).into_iter().next()).unwrap_or_default();
            window::icon(tab, icon);
        }
        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, on: i32) {
            if let Role::Page(_) = self.role { window::fullscreen(on != 0) }
        }
        fn on_status_message(&self, _browser: Option<&mut Browser>, value: Option<&CefString>) {
            if let Role::Page(_) = self.role { window::status(text(value)) }
        }
        fn on_console_message(&self, _browser: Option<&mut Browser>, _level: LogSeverity, message: Option<&CefString>, _source: Option<&CefString>, _line: i32) -> i32 {
            if !self.role.ours() { return 0 }
            // How our own pages speak to us: they load nothing from outside, so nobody else has this voice.
            if let Ok(command) = serde_json::from_str(&text(message)) {
                on_ui(move || window::command(&command));
            }
            1
        }
    }
}

wrap_resource_request_handler! {
    struct Gate { role: Role }
    impl ResourceRequestHandler {
        // On the network's thread, before each request, redirects included.
        fn on_before_resource_load(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, request: Option<&mut Request>, _callback: Option<&mut Callback>) -> ReturnValue {
            let Some(request) = request else { return ReturnValue::CONTINUE };
            let (url, kind) = (owned(request.url()), request.resource_type());
            let refused = match self.role {
                // What an agent's page plays, nobody hears.
                Role::Hidden { allow_private } => kind == ResourceType::MEDIA || (!allow_private && address::names_private(&url)),
                _ => false,
            };
            let blocked = !refused && shields::blocks(&url, &owned(request.first_party_for_cookies()), kind);
            if let (true, Some(browser)) = (blocked, browser) { shields::count(browser.identifier()) }
            if refused || blocked { ReturnValue::CANCEL } else { ReturnValue::CONTINUE }
        }
    }
}

wrap_request_handler! {
    struct Requests { role: Role }
    impl RequestHandler {
        fn on_before_browse(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, _gesture: i32, _redirect: i32) -> i32 {
            if let (false, true, Some(request)) = (self.role.ours(), frame.is_some_and(|f| f.is_main() != 0), request) {
                shields::before_page(id(browser), &owned(request.url()));
            }
            0
        }
        fn resource_request_handler(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>, _navigation: i32, _download: i32,
            _initiator: Option<&CefString>, _disable: Option<&mut i32>) -> Option<ResourceRequestHandler> {
            (!self.role.ours()).then(|| Gate::new(self.role))
        }
        fn on_open_urlfrom_tab(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, url: Option<&CefString>, how: WindowOpenDisposition, _gesture: i32) -> i32 {
            // A middle click, or Ctrl + click (Cmd on a Mac).
            if let (Role::Page(_), true) = (self.role, how != WindowOpenDisposition::CURRENT_TAB) {
                let url = text(url);
                on_ui(move || window::open(&url, how == WindowOpenDisposition::NEW_FOREGROUND_TAB));
                return 1;
            }
            0
        }
        fn on_render_process_terminated(&self, browser: Option<&mut Browser>, _status: TerminationStatus, _code: i32, _error: Option<&CefString>) {
            match self.role {
                Role::Hidden { .. } => agent::failed(id(browser), "the page crashed"),
                Role::Page(tab) => window::crashed(tab),
                _ => {}
            }
        }
    }
}

wrap_context_menu_handler! {
    struct Menu { role: Role }
    impl ContextMenuHandler {
        fn on_before_context_menu(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, model: Option<&mut MenuModel>) {
            let (Some(params), Some(model)) = (params, model) else { return };
            model.remove(VIEW_SOURCE);
            // The toolbar: its fields keep the usual menu, the rest has what lector lets one choose.
            if self.role == Role::Bar && params.is_editable() == 0 {
                model.clear();
                model.add_check_item(MINI, Some(&string("Keep playing when I leave")));
                model.set_checked(MINI, window::mini_is_on() as i32);
            }
            if !owned(params.link_url()).is_empty() {
                model.insert_item_at(0, OPEN_LINK, Some(&string("Open link in new tab")));
                model.insert_item_at(1, COPY_LINK, Some(&string("Copy link address")));
                model.insert_separator_at(2);
            }
        }
        fn on_context_menu_command(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, command: i32, _flags: EventFlags) -> i32 {
            let link = params.map(|p| owned(p.link_url())).unwrap_or_default();
            match command {
                MINI => on_ui(|| window::command(&serde_json::json!({ "do": "mini" }))),
                OPEN_LINK => on_ui(move || window::open(&link, false)),
                COPY_LINK => {
                    let code = format!("addEventListener('copy',e=>{{e.clipboardData.setData('text/plain',{});e.preventDefault();e.stopImmediatePropagation()}},{{capture:true,once:true}});document.execCommand('copy')", serde_json::Value::from(link));
                    devtools::send(id(browser), "Runtime.evaluate", serde_json::json!({ "expression": code, "userGesture": true }), |_| {});
                }
                _ => return 0,
            }
            1
        }
    }
}

wrap_download_handler! {
    struct Downloads { role: Role }
    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _url: Option<&CefString>, _method: Option<&CefString>) -> i32 {
            matches!(self.role, Role::Page(_) | Role::Popup) as i32
        }
        fn on_before_download(&self, _browser: Option<&mut Browser>, _item: Option<&mut DownloadItem>, _name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            // The desktop's own dialog asks where.
            if let Some(callback) = callback { callback.cont(None, 1) }
            1
        }
        fn on_download_updated(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, _callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = item else { return };
            let path = owned(item.full_path());
            let name = path.rsplit('/').next().unwrap_or_default();
            if name.is_empty() { return }
            window::status(if item.is_complete() != 0 { format!("Saved {path}") } else if item.is_canceled() != 0 { String::new() } else { format!("Saving {name}: {}%", item.percent_complete().max(0)) });
        }
    }
}

wrap_find_handler! {
    struct Finds { role: Role }
    impl FindHandler {
        fn on_find_result(&self, _browser: Option<&mut Browser>, _id: i32, count: i32, _rect: Option<&Rect>, active: i32, _last: i32) {
            if let Role::Page(_) = self.role { window::found(active, count) }
        }
    }
}

wrap_jsdialog_handler! {
    struct Dialogs { role: Role }
    impl JsdialogHandler {
        fn on_jsdialog(&self, browser: Option<&mut Browser>, _origin: Option<&CefString>, _kind: JsdialogType, message: Option<&CefString>, _default: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>, _suppress: Option<&mut i32>) -> i32 {
            // Nobody sees an agent's page: its question is answered with no, and the agent is told.
            let Role::Hidden { .. } = self.role else { return 0 };
            agent::said(id(browser), text(message));
            if let Some(callback) = callback { callback.cont(0, None) }
            1
        }
        fn on_before_unload_dialog(&self, _browser: Option<&mut Browser>, _message: Option<&CefString>, _reload: i32, callback: Option<&mut JsdialogCallback>) -> i32 {
            let Role::Hidden { .. } = self.role else { return 0 };
            if let Some(callback) = callback { callback.cont(1, None) }
            1
        }
    }
}

wrap_drag_handler! {
    struct Drags { role: Role }
    impl DragHandler {
        fn on_draggable_regions_changed(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, regions: Option<&[DraggableRegion]>) {
            if let Role::Bar = self.role { window::draggable(regions.unwrap_or_default()) }
        }
    }
}

wrap_render_handler! {
    struct Unseen;
    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect { *rect = Rect { x: 0, y: 0, width: agent::WIDTH, height: agent::HEIGHT } }
        }
    }
}

wrap_client! {
    struct Ears { role: Role }
    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(Life::new(self.role)) }
        fn load_handler(&self) -> Option<LoadHandler> { Some(Load::new(self.role)) }
        fn display_handler(&self) -> Option<DisplayHandler> { Some(Show::new(self.role)) }
        fn request_handler(&self) -> Option<RequestHandler> { Some(Requests::new(self.role)) }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> { Some(Menu::new(self.role)) }
        fn download_handler(&self) -> Option<DownloadHandler> { Some(Downloads::new(self.role)) }
        fn find_handler(&self) -> Option<FindHandler> { Some(Finds::new(self.role)) }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> { Some(Dialogs::new(self.role)) }
        fn drag_handler(&self) -> Option<DragHandler> { Some(Drags::new(self.role)) }
        fn render_handler(&self) -> Option<RenderHandler> { matches!(self.role, Role::Hidden { .. }).then(Unseen::new) }
    }
}

pub fn client(role: Role) -> Client {
    Ears::new(role)
}
