//! Tab bookkeeping. Pure data: no windows, no clocks (time is passed in).

pub type TabId = u32;

/// Best-effort model of a tab's back/forward list, rebuilt from finished page loads.
/// It only drives the look of the toolbar buttons; the buttons always work.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NavState {
    entries: Vec<String>,
    pos: usize,
}

impl NavState {
    pub fn visit(&mut self, url: &str) {
        if self.entries.is_empty() {
            self.entries.push(url.to_string());
            self.pos = 0;
        } else if self.entries[self.pos] == url {
            // reload or in-page change: nothing to do
        } else if self.pos > 0 && self.entries[self.pos - 1] == url {
            self.pos -= 1;
        } else if self.pos + 1 < self.entries.len() && self.entries[self.pos + 1] == url {
            self.pos += 1;
        } else {
            self.entries.truncate(self.pos + 1);
            self.entries.push(url.to_string());
            self.pos += 1;
        }
    }

    pub fn can_back(&self) -> bool {
        self.pos > 0
    }

    pub fn can_forward(&self) -> bool {
        self.pos + 1 < self.entries.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// The page's WebView has been destroyed to free memory; it is rebuilt on activation.
    pub suspended: bool,
    pub last_active_ms: u64,
    pub nav: NavState,
}

impl Tab {
    /// Title to show in the tab strip.
    pub fn display_title(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        match crate::input::host_of(&self.url) {
            Some(h) => h,
            None if self.url.is_empty() || self.url == "about:blank" => "新しいタブ".to_string(),
            None => self.url.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct TabModel {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: TabId,
}

impl TabModel {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            next_id: 1,
        }
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active
    }

    pub fn active(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Open a tab right after the active one and make it active.
    pub fn open(&mut self, url: &str, now_ms: u64) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let tab = Tab {
            id,
            url: url.to_string(),
            title: String::new(),
            loading: true,
            suspended: false,
            last_active_ms: now_ms,
            nav: NavState::default(),
        };
        let at = self
            .active
            .and_then(|a| self.index_of(a))
            .map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(at, tab);
        self.active = Some(id);
        id
    }

    /// Add a tab at the end without activating it. It starts suspended: its page is
    /// loaded only when the tab is first shown (used by session restore).
    pub fn restore(&mut self, url: &str, title: &str) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab {
            id,
            url: url.to_string(),
            title: title.to_string(),
            loading: false,
            suspended: true,
            last_active_ms: 0,
            nav: NavState::default(),
        });
        id
    }

    /// Move a tab so that it ends up at index `to` (clamped). Returns false if the tab is unknown.
    pub fn move_tab(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let tab = self.tabs.remove(from);
        let to = to.min(self.tabs.len());
        self.tabs.insert(to, tab);
        true
    }

    /// Close a tab. Returns the tab that became active, if the active one was closed.
    pub fn close(&mut self, id: TabId) -> Option<TabId> {
        let idx = self.index_of(id)?;
        self.tabs.remove(idx);
        if self.active == Some(id) {
            self.active = if self.tabs.is_empty() {
                None
            } else {
                Some(self.tabs[idx.min(self.tabs.len() - 1)].id)
            };
            return self.active;
        }
        None
    }

    pub fn activate(&mut self, id: TabId, now_ms: u64) -> bool {
        match self.get_mut(id) {
            Some(t) => {
                t.last_active_ms = now_ms;
                self.active = Some(id);
                true
            }
            None => false,
        }
    }

    /// Next (or previous) tab id, wrapping around.
    pub fn neighbor(&self, forward: bool) -> Option<TabId> {
        let i = self.active.and_then(|a| self.index_of(a))?;
        let n = self.tabs.len();
        let j = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        Some(self.tabs[j].id)
    }

    pub fn set_url(&mut self, id: TabId, url: String) {
        if let Some(t) = self.get_mut(id) {
            t.url = url;
        }
    }

    /// Record a finished page load in the tab's back/forward model.
    pub fn visit(&mut self, id: TabId, url: &str) {
        if let Some(t) = self.get_mut(id) {
            t.nav.visit(url);
        }
    }

    pub fn set_title(&mut self, id: TabId, title: String) {
        if let Some(t) = self.get_mut(id) {
            t.title = title;
        }
    }

    pub fn set_loading(&mut self, id: TabId, loading: bool) {
        if let Some(t) = self.get_mut(id) {
            t.loading = loading;
        }
    }

    pub fn set_suspended(&mut self, id: TabId, suspended: bool) {
        if let Some(t) = self.get_mut(id) {
            t.suspended = suspended;
            if suspended {
                t.loading = false;
            }
        }
    }

    /// Background tabs that have been idle for at least `idle_ms` and are still alive.
    pub fn suspend_candidates(&self, now_ms: u64, idle_ms: u64) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|t| {
                Some(t.id) != self.active
                    && !t.suspended
                    && now_ms.saturating_sub(t.last_active_ms) >= idle_ms
            })
            .map(|t| t.id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_inserts_after_active_and_activates() {
        let mut m = TabModel::new();
        let a = m.open("https://a.example/", 0);
        let b = m.open("https://b.example/", 1);
        m.activate(a, 2);
        let c = m.open("https://c.example/", 3);
        let order: Vec<TabId> = m.tabs().iter().map(|t| t.id).collect();
        assert_eq!(order, vec![a, c, b]);
        assert_eq!(m.active_id(), Some(c));
    }

    #[test]
    fn closing_active_picks_neighbor() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        let b = m.open("b", 0);
        let c = m.open("c", 0);
        m.activate(b, 0);
        assert_eq!(m.close(b), Some(c));
        assert_eq!(m.close(c), Some(a));
        assert_eq!(m.close(a), None);
        assert!(m.is_empty());
        assert_eq!(m.active_id(), None);
    }

    #[test]
    fn closing_inactive_keeps_active() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        let b = m.open("b", 0);
        assert_eq!(m.close(a), None);
        assert_eq!(m.active_id(), Some(b));
        assert_eq!(m.close(999), None);
    }

    #[test]
    fn neighbor_wraps() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        let b = m.open("b", 0);
        assert_eq!(m.neighbor(true), Some(a));
        assert_eq!(m.neighbor(false), Some(a));
        m.activate(a, 0);
        assert_eq!(m.neighbor(true), Some(b));
        assert_eq!(m.neighbor(false), Some(b));
    }

    #[test]
    fn suspend_candidates_skip_active_and_recent() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        let b = m.open("b", 0);
        let c = m.open("c", 0);
        m.activate(b, 500);
        m.activate(c, 900);
        let cand = m.suspend_candidates(1000, 600);
        assert_eq!(cand, vec![a]);
        m.set_suspended(a, true);
        assert!(m.suspend_candidates(1000, 600).is_empty());
        assert_eq!(m.suspend_candidates(1200, 600), vec![b]);
    }

    #[test]
    fn display_title_falls_back_to_host() {
        let mut m = TabModel::new();
        let a = m.open("https://www.example.com/x", 0);
        assert_eq!(m.get(a).unwrap().display_title(), "www.example.com");
        m.set_title(a, "  Hello ".into());
        assert_eq!(m.get(a).unwrap().display_title(), "Hello");
        let b = m.open("about:blank", 0);
        assert_eq!(m.get(b).unwrap().display_title(), "新しいタブ");
    }

    #[test]
    fn move_tab_reorders_and_clamps() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        let b = m.open("b", 0);
        let c = m.open("c", 0);
        let order = |m: &TabModel| m.tabs().iter().map(|t| t.id).collect::<Vec<_>>();
        assert!(m.move_tab(c, 0));
        assert_eq!(order(&m), vec![c, a, b]);
        assert!(m.move_tab(c, 99));
        assert_eq!(order(&m), vec![a, b, c]);
        assert!(m.move_tab(a, 1));
        assert_eq!(order(&m), vec![b, a, c]);
        assert!(!m.move_tab(42, 0));
        assert_eq!(m.active_id(), Some(c));
    }

    #[test]
    fn restored_tabs_are_suspended_and_inactive() {
        let mut m = TabModel::new();
        let a = m.restore("https://a.example/", "A");
        let b = m.restore("https://b.example/", "B");
        assert_eq!(m.active_id(), None);
        assert!(m.get(a).unwrap().suspended && !m.get(a).unwrap().loading);
        assert_eq!(m.get(b).unwrap().title, "B");
        assert_eq!(m.len(), 2);
        let c = m.open("https://c.example/", 5);
        assert_eq!(m.tabs().last().unwrap().id, c);
    }

    #[test]
    fn nav_state_tracks_back_and_forward() {
        let mut n = NavState::default();
        assert!(!n.can_back() && !n.can_forward());
        n.visit("a");
        n.visit("a");
        assert!(!n.can_back());
        n.visit("b");
        n.visit("c");
        assert!(n.can_back() && !n.can_forward());
        n.visit("b");
        assert!(n.can_back() && n.can_forward());
        n.visit("a");
        assert!(!n.can_back() && n.can_forward());
        n.visit("d");
        assert!(n.can_back() && !n.can_forward());
        n.visit("a");
        assert!(!n.can_back() && n.can_forward());
    }

    #[test]
    fn model_visit_updates_active_tab() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        m.visit(a, "a");
        m.visit(a, "b");
        assert!(m.get(a).unwrap().nav.can_back());
        m.visit(99, "x");
    }

    #[test]
    fn suspending_clears_loading() {
        let mut m = TabModel::new();
        let a = m.open("a", 0);
        assert!(m.get(a).unwrap().loading);
        m.set_suspended(a, true);
        assert!(!m.get(a).unwrap().loading);
    }
}
