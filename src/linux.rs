//! Linux-only hardening on top of WebKitGTK:
//!
//! * third-party cookies are rejected,
//! * the ad/tracker list is compiled into a WebKit content blocker, so blocked hosts are
//!   stopped at the network layer instead of only by the injected script.
//!
//! The content-blocker API is not wrapped by the `webkit2gtk` crate, so this module calls
//! the C functions directly. All of it runs on the GTK main thread.

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_void, CString};
use std::path::Path;
use std::ptr;
use std::rc::Rc;

use webkit2gtk::gio::ffi as gio_ffi;
use webkit2gtk::glib::translate::ToGlibPtr;
use webkit2gtk::glib::{self, Bytes};
use webkit2gtk::{
    CookieAcceptPolicy, CookieManagerExt, UserContentManager, WebContextExt, WebViewExt,
};
use webkit2gtk_sys as ffi;
use wry::WebViewExtUnix;

const FILTER_ID: &str = "sturm-adblock";

#[derive(Default)]
struct Shared {
    filter: Cell<*mut ffi::WebKitUserContentFilter>,
    pending: RefCell<Vec<UserContentManager>>,
}

pub struct Hardening {
    store: *mut ffi::WebKitUserContentFilterStore,
    shared: Rc<Shared>,
    started: bool,
}

unsafe extern "C" fn on_saved(
    source: *mut glib::gobject_ffi::GObject,
    res: *mut gio_ffi::GAsyncResult,
    data: *mut c_void,
) {
    // SAFETY: `data` is the `Rc<Shared>` leaked by `start_compile`; this runs once.
    let shared = Rc::from_raw(data as *const Shared);
    let mut err: *mut glib::ffi::GError = ptr::null_mut();
    let filter = ffi::webkit_user_content_filter_store_save_finish(source as *mut _, res, &mut err);
    if filter.is_null() {
        if !err.is_null() {
            glib::ffi::g_error_free(err);
        }
        eprintln!("sturm: could not compile the ad-block rules");
        return;
    }
    shared.filter.set(filter);
    for m in shared.pending.borrow_mut().drain(..) {
        let p: glib::translate::Stash<'_, *mut ffi::WebKitUserContentManager, _> = m.to_glib_none();
        ffi::webkit_user_content_manager_add_filter(p.0, filter);
    }
}

impl Hardening {
    pub fn new(dir: &Path) -> Self {
        let path = dir.join("filters");
        let _ = std::fs::create_dir_all(&path);
        let store = match CString::new(path.to_string_lossy().as_bytes()) {
            // SAFETY: valid NUL-terminated path; the store lives for the whole process.
            Ok(c) => unsafe { ffi::webkit_user_content_filter_store_new(c.as_ptr()) },
            Err(_) => ptr::null_mut(),
        };
        Self {
            store,
            shared: Rc::new(Shared::default()),
            started: false,
        }
    }

    /// Apply cookie policy and the content blocker to a freshly created tab.
    pub fn apply(&mut self, view: &wry::WebView) {
        let wk = view.webview();
        if let Some(cm) = wk.context().and_then(|c| c.cookie_manager()) {
            cm.set_accept_policy(CookieAcceptPolicy::NoThirdParty);
        }
        if let Some(ucm) = wk.user_content_manager() {
            self.add_filter(ucm);
        }
    }

    fn add_filter(&mut self, manager: UserContentManager) {
        if self.store.is_null() {
            return;
        }
        let filter = self.shared.filter.get();
        if !filter.is_null() {
            let p: glib::translate::Stash<'_, *mut ffi::WebKitUserContentManager, _> =
                manager.to_glib_none();
            // SAFETY: both pointers are live GObjects owned by WebKit / this struct.
            unsafe { ffi::webkit_user_content_manager_add_filter(p.0, filter) };
            return;
        }
        self.shared.pending.borrow_mut().push(manager);
        if !self.started {
            self.started = true;
            self.start_compile();
        }
    }

    fn start_compile(&self) {
        let json = sturm::blocklist::webkit_rules_json();
        let bytes = Bytes::from_owned(json.into_bytes());
        let id = CString::new(FILTER_ID).expect("static id");
        let data = Rc::into_raw(Rc::clone(&self.shared)) as *mut c_void;
        // SAFETY: `store` is non-null (checked by the caller); `on_saved` reclaims `data`.
        unsafe {
            let b: glib::translate::Stash<'_, *mut glib::ffi::GBytes, _> = bytes.to_glib_none();
            ffi::webkit_user_content_filter_store_save(
                self.store,
                id.as_ptr() as *const c_char,
                b.0,
                ptr::null_mut(),
                Some(on_saved),
                data,
            );
        }
    }
}
