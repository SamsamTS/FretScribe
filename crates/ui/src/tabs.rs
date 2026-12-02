//! The rules of a tab list: no drawing, and the content of a tab is the host's.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabId(u64);

impl TabId {
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// Never empty, and exactly one tab is active.
#[derive(Debug, Clone)]
pub struct TabList<T> {
    tabs: Vec<(TabId, T)>,
    active: usize,
    last_id: u64,
}

impl<T> TabList<T> {
    pub fn new(first: T) -> Self {
        Self { tabs: vec![(TabId(1), first)], active: 0, last_id: 1 }
    }

    /// In strip order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (TabId, &T)> {
        self.tabs.iter().map(|(id, tab)| (*id, tab))
    }

    pub fn active_id(&self) -> TabId {
        self.tabs[self.active].0
    }

    pub fn active(&self) -> &T {
        &self.tabs[self.active].1
    }

    pub fn active_mut(&mut self) -> &mut T {
        &mut self.tabs[self.active].1
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (TabId, &mut T)> {
        self.tabs.iter_mut().map(|(id, tab)| (*id, tab))
    }

    pub fn ids(&self) -> Vec<TabId> {
        self.tabs.iter().map(|t| t.0).collect()
    }

    pub fn get(&self, id: TabId) -> Option<&T> {
        self.position(id).map(|i| &self.tabs[i].1)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut T> {
        self.position(id).map(|i| &mut self.tabs[i].1)
    }

    fn position(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.0 == id)
    }

    /// Appends a tab and selects it.
    pub fn add(&mut self, tab: T) -> TabId {
        self.last_id += 1;
        let id = TabId(self.last_id);
        self.tabs.push((id, tab));
        self.active = self.tabs.len() - 1;
        id
    }

    pub fn select(&mut self, id: TabId) {
        if let Some(i) = self.position(id) {
            self.active = i;
        }
    }

    /// Selects the next or previous tab, wrapping around.
    pub fn cycle(&mut self, forward: bool) {
        let len = self.tabs.len();
        self.active = (self.active + if forward { 1 } else { len - 1 }) % len;
    }

    /// Removes a tab. Closing the active one selects its right neighbour, else the left one. The last tab stays:
    /// the list returns `Close::Last` and the host closes the app.
    pub fn close(&mut self, id: TabId) -> Close<T> {
        let Some(i) = self.position(id) else { return Close::Unknown };
        if self.tabs.len() == 1 {
            return Close::Last;
        }
        let (_, tab) = self.tabs.remove(i);
        if i < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        Close::Removed(tab)
    }

    /// Every tab but `id`, in the order to close them.
    pub fn others(&self, id: TabId) -> Vec<TabId> {
        self.tabs.iter().map(|t| t.0).filter(|&t| t != id).collect()
    }

    pub fn right_of(&self, id: TabId) -> Vec<TabId> {
        let from = self.position(id).map_or(self.tabs.len(), |i| i + 1);
        self.tabs[from..].iter().map(|t| t.0).collect()
    }

    /// Moves a tab to position `to`; the active tab stays active.
    pub fn move_to(&mut self, id: TabId, to: usize) {
        let Some(from) = self.position(id) else { return };
        let active = self.active_id();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), tab);
        self.select(active);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Close<T> {
    Removed(T),
    Last,
    Unknown,
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/ui/tabs.rs"]
mod tests;
