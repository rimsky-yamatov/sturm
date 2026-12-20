//! Linux-only hardening on top of WebKitGTK.
pub struct Hardening;
impl Hardening {
    pub fn new(_dir: &std::path::Path) -> Self {
        Hardening
    }
    pub fn apply(&mut self, _view: &wry::WebView) {}
}
