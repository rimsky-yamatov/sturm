//! The windowed application: one window, one chrome WebView, one WebView per tab.

use std::borrow::Cow;
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::dpi::LogicalPosition;
use wry::http::Response;
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

use crate::fatal;
use sturm::blocklist;
use sturm::downloads::{self, Downloads};
use sturm::input::{self, HOME_URL};
use sturm::json::quote;
use sturm::memory::{self, Sampler};
use sturm::pages;
use sturm::session;
use sturm::store::{self, Store};
use sturm::tabs::{TabId, TabModel};
use sturm::ui;

/// How often background work (tab suspension, memory label) runs.
const TICK: Duration = Duration::from_secs(10);
const DEFAULT_SUSPEND_MINUTES: u64 = 15;
const SMOKE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Open a window, load a blank page, then exit 0 (used by CI).
    pub smoke: bool,
    /// URL to open at startup instead of the home page.
    pub start_url: Option<String>,
}

#[derive(Debug)]
enum UserEvent {
    /// Message from the chrome WebView.
    Ui(String),
    /// Keyboard shortcut forwarded from a page.
    Key(String),
    Title(TabId, String),
    /// Page load started (`false`) or finished (`true`) with the current URL.
    Load(TabId, String, bool),
    OpenTab(String),
    /// Result of a script run by the smoke test.
    Smoke(String),
    /// A download began; the file goes to the given path.
    DownloadStarted(String, PathBuf),
    /// A download ended (url, path, success).
    DownloadDone(String, Option<PathBuf>, bool),
    /// A request from the downloads page (open folder, clear list).
    DownloadAction(pages::Action),
}

type Proxy = EventLoopProxy<UserEvent>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn logical_size(window: &Window) -> (u32, u32) {
    let s = window.inner_size().to_logical::<f64>(window.scale_factor());
    (
        s.width.round().max(1.0) as u32,
        s.height.round().max(1.0) as u32,
    )
}

fn chrome_rect(window: &Window, find_open: bool) -> Rect {
    let (w, _) = logical_size(window);
    Rect {
        position: LogicalPosition::new(0, 0).into(),
        size: LogicalSize::new(w, ui::chrome_height(find_open)).into(),
    }
}

fn content_rect(window: &Window, find_open: bool) -> Rect {
    let (w, h) = logical_size(window);
    let top = ui::chrome_height(find_open);
    Rect {
        position: LogicalPosition::new(0, top).into(),
        size: LogicalSize::new(w, h.saturating_sub(top).max(1)).into(),
    }
}

/// Windows: WebView2 is Chromium, so the block list is applied as host-resolver rules (network
/// layer) and third-party cookies are switched off. Every WebView must use the same arguments.
#[cfg(windows)]
fn platform(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    use wry::WebViewBuilderExtWindows;
    builder.with_additional_browser_args(blocklist::chromium_args())
}

#[cfg(not(windows))]
fn platform(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    builder
}

/// Download handling: files go to the download folder and never overwrite an existing file.
///
/// WebKitGTK keeps one download handler per WebContext and the first one registered wins, so on
/// Linux this is attached to the first WebView (the chrome). WebView2 handles downloads per
/// WebView, so on Windows it is attached to every tab.
fn with_downloads<'a>(builder: WebViewBuilder<'a>, proxy: &Proxy) -> WebViewBuilder<'a> {
    let p_start = proxy.clone();
    let p_done = proxy.clone();
    builder
        .with_download_started_handler(move |url, path| {
            let dir = downloads::download_dir();
            let _ = std::fs::create_dir_all(&dir);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let target = downloads::unique_path(&dir, &name, |p| p.exists());
            *path = target.clone();
            let _ = p_start.send_event(UserEvent::DownloadStarted(url, target));
            true
        })
        .with_download_completed_handler(move |url, path, ok| {
            let _ = p_done.send_event(UserEvent::DownloadDone(url, path, ok));
        })
}

#[cfg(not(target_os = "linux"))]
fn attach(builder: WebViewBuilder<'_>, window: &Window) -> wry::Result<WebView> {
    builder.build_as_child(window)
}

#[cfg(target_os = "linux")]
fn attach(builder: WebViewBuilder<'_>, fixed: &gtk::Fixed) -> wry::Result<WebView> {
    use wry::WebViewBuilderExtUnix;
    builder.build_gtk(fixed)
}

struct Browser {
    window: Window,
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
    ctx: WebContext,
    ui: WebView,
    views: HashMap<TabId, WebView>,
    model: TabModel,
    store: Arc<Mutex<Store>>,
    downloads: Arc<Mutex<Downloads>>,
    /// Random per run; only the downloads page knows it.
    token: Arc<String>,
    proxy: Proxy,
    started: Instant,
    suspend_ms: u64,
    smoke: bool,
    smoke_deadline: Instant,
    ui_ready: bool,
    first_load_done: bool,
    smoke_step: u8,
    smoke_expect: Option<TabId>,
    smoke_first: Option<TabId>,
    protocol_registered: bool,
    smoke_find: Option<bool>,
    smoke_action: bool,
    data_dir: PathBuf,
    find_open: bool,
    sampler: Sampler,
    memory_text: String,
    last_session: String,
    #[cfg(target_os = "linux")]
    hardening: crate::linux::Hardening,
}

impl Browser {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn unix_ts() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    // ---------------------------------------------------------------- views

    fn make_content(&mut self, id: TabId, url: &str) {
        let p_ipc = self.proxy.clone();
        let p_title = self.proxy.clone();
        let p_load = self.proxy.clone();
        let p_new = Mutex::new(self.proxy.clone());
        let store = Arc::clone(&self.store);
        let downloads_list = Arc::clone(&self.downloads);
        let token = Arc::clone(&self.token);
        let p_act = Mutex::new(self.proxy.clone());

        let builder = platform(WebViewBuilder::new_with_web_context(&mut self.ctx))
            .with_bounds(content_rect(&self.window, self.find_open))
            .with_visible(false)
            .with_url(url)
            .with_devtools(cfg!(debug_assertions))
            .with_initialization_script_for_main_only(ui::SHORTCUT_JS, true)
            .with_initialization_script_for_main_only(blocklist::shim_js(), false)
            // Pages may only send keyboard-shortcut commands, nothing else.
            .with_ipc_handler(move |req| {
                if let Some(k) = req.body().strip_prefix("key|") {
                    if ui::KEY_COMMANDS.contains(&k) {
                        let _ = p_ipc.send_event(UserEvent::Key(k.to_string()));
                    }
                }
            })
            .with_document_title_changed_handler(move |t| {
                let _ = p_title.send_event(UserEvent::Title(id, t));
            })
            .with_on_page_load_handler(move |ev, u| {
                let done = matches!(ev, PageLoadEvent::Finished);
                let _ = p_load.send_event(UserEvent::Load(id, u, done));
            })
            // window.open / target=_blank become new tabs.
            .with_new_window_req_handler(move |u, _| {
                let _ = lock(&p_new).send_event(UserEvent::OpenTab(u));
                NewWindowResponse::Deny
            });

        #[cfg(not(target_os = "linux"))]
        let builder = with_downloads(builder, &self.proxy);

        // WebKitGTK shares one protocol table per WebContext, so register it only once there;
        // WebView2 needs it on every WebView.
        let builder = if cfg!(target_os = "linux") && self.protocol_registered {
            builder
        } else {
            builder.with_custom_protocol("sturm".into(), move |_id, req| {
                let uri = req.uri().to_string();
                if let Some(action) = pages::parse_action(&uri, &token) {
                    let _ = lock(&p_act).send_event(UserEvent::DownloadAction(action));
                    return Response::builder()
                        .status(204)
                        .body(Cow::Borrowed(&b""[..]))
                        .expect("static response");
                }
                let html = {
                    let s = lock(&store);
                    match pages::route(&uri) {
                        Some("history") => Some(pages::history_page(&s.recent_history(500))),
                        Some("bookmarks") => Some(pages::bookmarks_page(s.bookmarks())),
                        Some("downloads") => Some(pages::downloads_page(
                            &lock(&downloads_list).newest_first(),
                            &token,
                        )),
                        _ => None,
                    }
                };
                match html {
                    Some(h) => Response::builder()
                        .header("Content-Type", "text/html; charset=utf-8")
                        .header("Cache-Control", "no-store")
                        .body(Cow::Owned(h.into_bytes())),
                    None => Response::builder()
                        .status(404)
                        .body(Cow::Borrowed(&b"not found"[..])),
                }
                .expect("static response")
            })
        };
        self.protocol_registered = true;

        #[cfg(not(target_os = "linux"))]
        let view = attach(builder, &self.window);
        #[cfg(target_os = "linux")]
        let view = attach(builder, &self.fixed);

        match view {
            Ok(v) => {
                #[cfg(target_os = "linux")]
                self.hardening.apply(&v);
                self.views.insert(id, v);
            }
            Err(e) => {
                eprintln!("sturm: could not create a web view: {e}");
                fatal::log(&format!("could not create a tab web view: {e}"));
                if self.views.is_empty() {
                    fatal::fail(&format!(
                        "ページを表示する WebView を作れませんでした。\n\n{e}\n\n{}",
                        webview_hint()
                    ));
                }
            }
        }
    }

    fn active_view(&self) -> Option<&WebView> {
        self.model.active_id().and_then(|id| self.views.get(&id))
    }

    /// Make `id` the visible tab, rebuilding its WebView if it was suspended.
    fn show(&mut self, id: TabId) {
        let now = self.now_ms();
        if !self.model.activate(id, now) {
            return;
        }
        if !self.views.contains_key(&id) {
            let url = self
                .model
                .get(id)
                .map(|t| t.url.clone())
                .unwrap_or_default();
            self.model.set_suspended(id, false);
            self.model.set_loading(id, true);
            self.make_content(id, &url);
        }
        let rect = content_rect(&self.window, self.find_open);
        for (vid, v) in &self.views {
            let on = *vid == id;
            let _ = v.set_visible(on);
            if on {
                let _ = v.set_bounds(rect);
            }
        }
        if let Some(v) = self.views.get(&id) {
            let _ = v.focus();
        }
        self.push_ui();
        self.sync_title();
        self.save_session();
    }

    fn open_tab(&mut self, url: &str) {
        let now = self.now_ms();
        let id = self.model.open(url, now);
        self.make_content(id, url);
        self.show(id);
    }

    fn close_tab(&mut self, id: TabId) {
        self.views.remove(&id);
        let next = self.model.close(id);
        if self.model.is_empty() {
            self.open_tab(HOME_URL);
        } else if let Some(n) = next {
            self.show(n);
        } else {
            self.push_ui();
        }
        self.save_session();
    }

    fn navigate(&mut self, url: String) {
        let Some(id) = self.model.active_id() else {
            return;
        };
        self.model.set_url(id, url.clone());
        self.model.set_loading(id, true);
        match self.views.get(&id) {
            Some(v) => {
                let _ = v.load_url(&url);
            }
            None => self.show(id),
        }
        self.push_ui();
    }

    fn relayout(&self) {
        let _ = self
            .ui
            .set_bounds(chrome_rect(&self.window, self.find_open));
        if let Some(v) = self.active_view() {
            let _ = v.set_bounds(content_rect(&self.window, self.find_open));
        }
    }

    /// Remember the open tabs so the next start can restore them.
    fn save_session(&mut self) {
        if self.smoke {
            return;
        }
        let text = session::serialize(&session::from_model(&self.model));
        if text != self.last_session && session::save(&self.data_dir, &text).is_ok() {
            self.last_session = text;
        }
    }

    /// Reopen the tabs of a saved session. Only the active one is loaded; the rest wait
    /// (suspended) until they are selected.
    fn restore(&mut self, s: &session::Session) {
        let ids: Vec<TabId> = s
            .tabs
            .iter()
            .map(|t| self.model.restore(&t.url, &t.title))
            .collect();
        if let Some(&id) = ids.get(s.active).or(ids.first()) {
            self.show(id);
        }
    }

    fn refresh_memory(&mut self) {
        self.memory_text = memory::format_bytes(self.sampler.sample());
    }

    // ------------------------------------------------------------ find bar

    fn set_find(&mut self, open: bool) {
        if open {
            self.find_open = true;
            self.relayout();
            let _ = self.ui.focus();
            let _ = self
                .ui
                .evaluate_script("window.sturm&&window.sturm.showFind(true)");
        } else if self.find_open {
            self.find_open = false;
            self.relayout();
            let _ = self
                .ui
                .evaluate_script("window.sturm&&window.sturm.showFind(false)");
            if let Some(v) = self.active_view() {
                let _ = v.evaluate_script("getSelection().removeAllRanges()");
                let _ = v.focus();
            }
        }
    }

    /// Find `text` in the active page. `incremental` restarts from the start of the current match
    /// (find-as-you-type); otherwise the search moves on to the next or previous match.
    fn find(&self, text: &str, backwards: bool, incremental: bool) {
        let Some(v) = self.active_view() else { return };
        let collapse = if incremental {
            "if(s.rangeCount)s.collapseToStart();"
        } else {
            ""
        };
        let js = format!(
            "(()=>{{const q={};const s=getSelection();if(!q){{s.removeAllRanges();return}}{collapse}window.find(q,false,{backwards},true,false,false,false)}})()",
            quote(text)
        );
        let _ = v.evaluate_script(&js);
    }

    // ------------------------------------------------------------------ ui

    fn push_ui(&self) {
        if !self.ui_ready {
            return;
        }
        let bookmarked = self
            .model
            .active()
            .is_some_and(|t| lock(&self.store).is_bookmarked(&t.url));
        let downloading = lock(&self.downloads).active_count();
        let json = ui::state_json(&self.model, bookmarked, &self.memory_text, downloading);
        let _ = self
            .ui
            .evaluate_script(&format!("window.sturm&&window.sturm.render({json})"));
    }

    fn sync_title(&self) {
        self.window.set_title(&ui::window_title(&self.model));
    }

    fn focus_address_bar(&self) {
        let _ = self.ui.focus();
        let _ = self
            .ui
            .evaluate_script("window.sturm&&window.sturm.focusAddr()");
    }

    fn on_ui(&mut self, msg: &str) {
        if let Some(k) = msg.strip_prefix("key|") {
            return self.on_key(k);
        }
        if let Some(text) = msg.strip_prefix("nav|") {
            let url = input::resolve(text);
            self.navigate(url);
            return;
        }
        if let Some(id) = msg.strip_prefix("close|").and_then(|s| s.parse().ok()) {
            return self.close_tab(id);
        }
        if let Some(id) = msg.strip_prefix("select|").and_then(|s| s.parse().ok()) {
            return self.show(id);
        }
        if let Some(rest) = msg.strip_prefix("move|") {
            if let Some((id, to)) = rest.split_once('|') {
                if let (Ok(id), Ok(to)) = (id.parse(), to.parse()) {
                    if self.model.move_tab(id, to) {
                        self.push_ui();
                        self.save_session();
                    }
                }
            }
            return;
        }
        if let Some(t) = msg.strip_prefix("find|") {
            return self.find(t, false, true);
        }
        if let Some(t) = msg.strip_prefix("findnext|") {
            return self.find(t, false, false);
        }
        if let Some(t) = msg.strip_prefix("findprev|") {
            return self.find(t, true, false);
        }
        match msg {
            "ready" => {
                self.ui_ready = true;
                self.refresh_memory();
                self.push_ui();
            }
            "findclose" => self.set_find(false),
            "new" => self.on_key("new"),
            other => self.on_key(other),
        }
    }

    fn on_key(&mut self, key: &str) {
        match key {
            "new" => {
                self.open_tab(HOME_URL);
            }
            "close" => {
                if let Some(id) = self.model.active_id() {
                    self.close_tab(id);
                }
            }
            "focus" => self.focus_address_bar(),
            "find" => self.set_find(true),
            "reload" => {
                let loading = self.model.active().is_some_and(|t| t.loading);
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script(if loading {
                        "window.stop()"
                    } else {
                        "location.reload()"
                    });
                }
                if loading {
                    if let Some(id) = self.model.active_id() {
                        self.model.set_loading(id, false);
                        self.push_ui();
                    }
                }
            }
            "back" => {
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script("history.back()");
                }
            }
            "forward" => {
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script("history.forward()");
                }
            }
            "bookmark" => {
                if let Some(t) = self.model.active() {
                    let (url, title) = (t.url.clone(), t.title.clone());
                    if input::host_of(&url).is_some() && pages::route(&url).is_none() {
                        lock(&self.store).toggle_bookmark(&url, &title);
                        self.push_ui();
                    }
                }
            }
            "history" => self.open_internal("sturm://history"),
            "bookmarks" => self.open_internal("sturm://bookmarks"),
            "downloads" => self.open_internal("sturm://downloads"),
            "next" => {
                if let Some(id) = self.model.neighbor(true) {
                    self.show(id);
                }
            }
            "prev" => {
                if let Some(id) = self.model.neighbor(false) {
                    self.show(id);
                }
            }
            _ => {}
        }
    }

    /// Open a built-in page, reusing the active tab if it is already blank.
    fn open_internal(&mut self, url: &str) {
        self.open_tab(url);
    }

    // -------------------------------------------------------------- events

    fn on_user(&mut self, ev: UserEvent, flow: &mut ControlFlow) {
        if std::env::var_os("STURM_TRACE").is_some() {
            eprintln!("event: {ev:?}");
        }
        match ev {
            UserEvent::Ui(m) => {
                self.on_ui(&m);
                // The first page may finish loading before the chrome reports ready.
                if self.smoke && m == "ready" && self.first_load_done {
                    if let Some(id) = self.model.active_id() {
                        self.smoke_advance(id, flow);
                    }
                }
            }
            UserEvent::Key(k) => self.on_key(&k),
            UserEvent::DownloadStarted(url, path) => {
                lock(&self.downloads).start(&url, path, Self::unix_ts());
                self.push_ui();
            }
            UserEvent::DownloadAction(action) => {
                match action {
                    pages::Action::OpenFolder(id) => {
                        let path = lock(&self.downloads).get(id).map(|d| d.path.clone());
                        if let Some(p) = path {
                            open_folder(&p);
                        }
                    }
                    pages::Action::ClearDownloads => lock(&self.downloads).clear_finished(),
                }
                self.smoke_action = true;
                self.push_ui();
            }
            UserEvent::DownloadDone(url, path, ok) => {
                lock(&self.downloads).finish(&url, path, ok);
                self.push_ui();
            }
            UserEvent::Smoke(r) => self.smoke_find = Some(r.contains("履歴")),
            UserEvent::OpenTab(url) => {
                if input::host_of(&url).is_some() {
                    self.open_tab(&url);
                }
            }
            UserEvent::Title(id, title) => {
                self.model.set_title(id, title);
                self.remember_visit(id);
                self.push_ui();
                self.save_session();
                if self.model.active_id() == Some(id) {
                    self.sync_title();
                }
            }
            UserEvent::Load(id, url, done) => {
                if !url.is_empty() && url != "about:blank" {
                    if done {
                        self.model.visit(id, &url);
                    }
                    self.model.set_url(id, url);
                }
                self.model.set_loading(id, !done);
                if done {
                    self.remember_visit(id);
                    self.first_load_done = true;
                }
                self.push_ui();
                if done {
                    self.save_session();
                }
                if self.smoke && done {
                    self.smoke_advance(id, flow);
                }
            }
        }
    }

    /// Scripted end-to-end check used by `--smoke`: open tabs, serve built-in pages,
    /// suspend background tabs, resume one, and verify the bookkeeping at each step.
    fn smoke_advance(&mut self, id: TabId, flow: &mut ControlFlow) {
        if !self.ui_ready {
            return;
        }
        if self.smoke_expect.is_some_and(|e| e != id) {
            return;
        }
        let ok = match self.smoke_step {
            0 => {
                self.smoke_first = Some(id);
                self.smoke_step = 1;
                self.open_tab("sturm://history");
                self.smoke_expect = self.model.active_id();
                true
            }
            1 => {
                let ok = self.model.len() == 2 && self.views.len() == 2;
                // Find-in-page: select the heading of the history page and read the selection back.
                if let Some(v) = self.active_view() {
                    let p = self.proxy.clone();
                    let _ = v.evaluate_script_with_callback(
                        "(()=>{window.find('履歴',false,false,true,false,false,false);return getSelection().toString()})()",
                        move |r| {
                            let _ = p.send_event(UserEvent::Smoke(r));
                        },
                    );
                }
                // A request that carries the run's token must reach the browser (and be handled).
                if let Some(v) = self.active_view() {
                    // WebKitGTK shows sturm://name; WebView2 rewrites it to http://sturm.name.
                    let _ = v.evaluate_script(&format!(
                        "(()=>{{const b=location.protocol==='sturm:'?'sturm://downloads':location.protocol+'//sturm.downloads';new Image().src=b+'/clear?t={}'}})()",
                        self.token
                    ));
                }
                self.smoke_step = 2;
                self.open_tab("sturm://bookmarks");
                self.smoke_expect = self.model.active_id();
                ok
            }
            2 => {
                let ok = self.model.len() == 3 && self.views.len() == 3;
                let active = self.model.active_id();
                let background: Vec<TabId> = self
                    .model
                    .tabs()
                    .iter()
                    .map(|t| t.id)
                    .filter(|t| Some(*t) != active)
                    .collect();
                for t in background {
                    self.views.remove(&t);
                    self.model.set_suspended(t, true);
                }
                let ok = ok && self.views.len() == 1;
                self.smoke_step = 3;
                let first = self.smoke_first.unwrap_or(0);
                self.smoke_expect = Some(first);
                self.show(first);
                ok
            }
            _ => {
                let suspended = self.model.tabs().iter().filter(|t| t.suspended).count();
                let ok = self.views.len() == 2
                    && suspended == 1
                    && self.model.active_id() == self.smoke_first;
                if ok {
                    if let Err(why) = self.smoke_extras() {
                        eprintln!("SMOKE FAILED: {why}");
                        *flow = ControlFlow::ExitWithCode(1);
                        return;
                    }
                    let first = self.smoke_first.unwrap_or(0);
                    self.close_tab(first);
                    println!("SMOKE OK");
                    *flow = ControlFlow::ExitWithCode(0);
                    return;
                }
                false
            }
        };
        if !ok {
            eprintln!(
                "SMOKE FAILED at step {} (tabs={}, views={})",
                self.smoke_step,
                self.model.len(),
                self.views.len()
            );
            *flow = ControlFlow::ExitWithCode(1);
        }
    }

    /// Checks for find, reorder, session and memory, run at the end of the smoke test.
    fn smoke_extras(&mut self) -> Result<(), String> {
        if self.smoke_find != Some(true) {
            return Err(format!(
                "find-in-page did not select the text ({:?})",
                self.smoke_find
            ));
        }
        if !self.smoke_action {
            return Err("downloads action with the token was not delivered".into());
        }
        // Reorder: move the last tab to the front.
        let last = self.model.tabs().last().map(|t| t.id).ok_or("no tabs")?;
        if !self.model.move_tab(last, 0) || self.model.tabs()[0].id != last {
            return Err("reordering tabs failed".into());
        }
        // Session: what we would save must parse back to the same tabs.
        let snap = session::from_model(&self.model);
        if snap.tabs.len() != 2 || session::parse(&session::serialize(&snap)) != snap {
            return Err(format!(
                "session round-trip failed ({} tabs)",
                snap.tabs.len()
            ));
        }
        // Memory: this process alone uses some.
        self.refresh_memory();
        if self.memory_text.is_empty() {
            return Err("memory sampling returned nothing".into());
        }
        // Find bar: it takes space from the page and gives it back.
        self.set_find(true);
        let open = self.find_open && ui::chrome_height(true) > ui::chrome_height(false);
        self.set_find(false);
        if !open || self.find_open {
            return Err("find bar did not open and close".into());
        }
        Ok(())
    }

    fn remember_visit(&self, id: TabId) {
        if let Some(t) = self.model.get(id) {
            let web = t.url.starts_with("http://") || t.url.starts_with("https://");
            if web && !t.loading && pages::route(&t.url).is_none() {
                lock(&self.store).add_history(Self::unix_ts(), &t.url, &t.title);
            }
        }
    }

    /// Periodic work: free the memory of tabs that have been idle for a while.
    fn tick(&mut self, flow: &mut ControlFlow) {
        if self.smoke && Instant::now() >= self.smoke_deadline {
            eprintln!(
                "SMOKE FAILED: timed out (ui_ready={}, loaded={})",
                self.ui_ready, self.first_load_done
            );
            *flow = ControlFlow::ExitWithCode(1);
            return;
        }
        if self.suspend_ms != 0 {
            let now = self.now_ms();
            for id in self.model.suspend_candidates(now, self.suspend_ms) {
                self.views.remove(&id);
                self.model.set_suspended(id, true);
            }
        }
        self.refresh_memory();
        self.push_ui();
    }
}

/// Random per-run token (std's hasher is randomly seeded, so no extra dependency is needed).
fn make_token() -> String {
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Show the folder of a downloaded file in the system file manager. The file itself is never run.
fn open_folder(path: &Path) {
    #[cfg(windows)]
    let child = {
        use std::os::windows::process::CommandExt;
        Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
    };
    #[cfg(not(windows))]
    let child = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    if let Ok(mut c) = child {
        // Reap the helper so it does not linger as a zombie.
        std::thread::spawn(move || {
            let _ = c.wait();
        });
    }
}

fn warm_dns(hosts: Vec<String>) {
    std::thread::spawn(move || {
        for h in hosts {
            let _ = (h.as_str(), 443).to_socket_addrs();
        }
    });
}

/// On Windows, use a fixed-version WebView2 runtime unpacked next to `sturm.exe` (Windows 7).
/// A `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` set by the user always wins.
pub fn use_bundled_webview2() {
    #[cfg(windows)]
    {
        if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.to_path_buf()));
        match dir {
            Some(d) => match sturm::webview2::find_fixed_runtime(&d) {
                Some(found) => {
                    fatal::log(&format!(
                        "using the WebView2 runtime in {}",
                        found.display()
                    ));
                    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &found);
                }
                None => fatal::log(&format!(
                    "no WebView2 runtime found under {}; using the installed one",
                    d.display()
                )),
            },
            None => fatal::log("could not find the folder of sturm.exe"),
        }
    }
}

/// What to try when the web engine cannot start.
fn webview_hint() -> &'static str {
    if cfg!(windows) {
        "WebView2 ランタイムが見つからないか、起動できません。\n\n【Windows 7】sturm.exe と同じフォルダの「webview2」フォルダに、固定バージョンのランタイム 109 を展開してください（msedgewebview2.exe が webview2 フォルダの直下か、その 1 つ下のフォルダに入っていれば自動で使われます）。\n【Windows 10 / 11】Microsoft の「WebView2 ランタイム」をインストールしてください。\n\n手順の詳細は docs/WINDOWS7.md を見てください。"
    } else {
        "libwebkit2gtk-4.1 と libgtk-3 が入っているか確認してください。"
    }
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("STURM_DATA_DIR")
        .filter(|p| !p.is_empty())
        .map_or_else(store::default_data_dir, PathBuf::from)
}

pub fn run(opts: Options) -> ! {
    fatal::log("creating the event loop");
    let event_loop: EventLoop<UserEvent> = EventLoopBuilder::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Sturm")
        .with_inner_size(LogicalSize::new(1200.0, 800.0))
        .build(&event_loop)
        .unwrap_or_else(|e| fatal::fail(&format!("ウィンドウを作れませんでした。\n\n{e}")));
    fatal::log("window created");

    #[cfg(target_os = "linux")]
    let fixed = {
        use gtk::prelude::*;
        use tao::platform::unix::WindowExtUnix;
        let fixed = gtk::Fixed::new();
        window
            .default_vbox()
            .expect("tao window has no vbox")
            .pack_start(&fixed, true, true, 0);
        fixed.show_all();
        fixed
    };

    let dir = data_dir();
    let store = Arc::new(Mutex::new(if opts.smoke {
        Store::in_memory()
    } else {
        Store::open(&dir)
    }));
    let mut ctx = WebContext::new(if opts.smoke {
        None
    } else {
        Some(dir.join("webview"))
    });

    fatal::log("creating the browser chrome (WebView)");
    let p_ui = proxy.clone();
    let chrome = platform(WebViewBuilder::new_with_web_context(&mut ctx))
        .with_bounds(chrome_rect(&window, false))
        .with_html(ui::CHROME_HTML)
        .with_initialization_script(ui::SHORTCUT_JS)
        .with_ipc_handler(move |req| {
            let _ = p_ui.send_event(UserEvent::Ui(req.body().clone()));
        })
        // The chrome never navigates away from its own page.
        .with_navigation_handler(|u| u.starts_with("about:") || u.starts_with("data:"))
        .with_devtools(cfg!(debug_assertions));
    #[cfg(target_os = "linux")]
    let chrome = with_downloads(chrome, &proxy);
    #[cfg(not(target_os = "linux"))]
    let ui_view = attach(chrome, &window);
    #[cfg(target_os = "linux")]
    let ui_view = attach(chrome, &fixed);
    let ui_view = ui_view.unwrap_or_else(|e| {
        fatal::fail(&format!(
            "ブラウザの画面（WebView）を作れませんでした。\n\n{e}\n\n{}",
            webview_hint()
        ))
    });
    fatal::log("browser chrome created");

    let suspend_minutes = std::env::var("STURM_SUSPEND_MINUTES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_SUSPEND_MINUTES);

    let mut browser = Browser {
        window,
        #[cfg(target_os = "linux")]
        fixed,
        ctx,
        ui: ui_view,
        views: HashMap::new(),
        model: TabModel::new(),
        store: Arc::clone(&store),
        downloads: Arc::new(Mutex::new(Downloads::new())),
        token: Arc::new(make_token()),
        proxy,
        started: Instant::now(),
        suspend_ms: suspend_minutes * 60_000,
        smoke: opts.smoke,
        smoke_deadline: Instant::now() + SMOKE_TIMEOUT,
        ui_ready: false,
        first_load_done: false,
        smoke_step: 0,
        smoke_expect: None,
        smoke_first: None,
        protocol_registered: false,
        smoke_find: None,
        smoke_action: false,
        data_dir: dir.clone(),
        find_open: false,
        sampler: Sampler::new(),
        memory_text: String::new(),
        last_session: String::new(),
        #[cfg(target_os = "linux")]
        hardening: crate::linux::Hardening::new(&dir),
    };

    // Reopen last time's tabs (lazily), then the page asked for on the command line.
    fatal::log("opening tabs");
    let restored = if opts.smoke {
        None
    } else {
        session::load(&dir)
    };
    if let Some(s) = &restored {
        browser.restore(s);
    }
    if opts.smoke {
        browser.open_tab("about:blank");
    } else if let Some(url) = opts.start_url.as_deref().map(input::resolve) {
        browser.open_tab(&url);
    } else if restored.is_none() {
        browser.open_tab(HOME_URL);
    }

    if !opts.smoke {
        let mut hosts = lock(&store).top_hosts(8);
        hosts.push("www.google.com".to_string());
        warm_dns(hosts);
    }

    fatal::log("tabs opened");
    fatal::log("starting the event loop");
    let tick = if opts.smoke {
        Duration::from_secs(1)
    } else {
        TICK
    };
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + tick);
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => browser.relayout(),
            Event::UserEvent(ev) => browser.on_user(ev, flow),
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => browser.tick(flow),
            _ => {}
        }
    })
}
