//! Which tab an open or a Save As lands on: pure rules over a summary of the tabs.

use std::path::{Path, PathBuf};

use fretscribe_ui::tabs::TabId;

use crate::paths::same_file;

/// What a tab holds, as far as these rules care.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Home,
    /// A form, a creation in progress, or a project without a file.
    Other,
    Project(PathBuf),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Open {
    /// The project is open there already.
    Existing(TabId),
    /// A home tab takes it.
    Reuse(TabId),
    New,
}

/// The tab holding the file `path`, other than `except`.
pub fn holder(tabs: &[(TabId, Kind)], path: &Path, except: Option<TabId>) -> Option<TabId> {
    tabs.iter().find(|(id, k)| Some(*id) != except && matches!(k, Kind::Project(p) if same_file(p, path))).map(|t| t.0)
}

/// Where opening `path` goes: its own tab if it has one, else the active home tab, else any home tab, else a new tab.
pub fn plan_open(tabs: &[(TabId, Kind)], active: TabId, path: &Path) -> Open {
    if let Some(id) = holder(tabs, path, None) {
        return Open::Existing(id);
    }
    let home = |id: &TabId| tabs.iter().any(|(t, k)| t == id && *k == Kind::Home);
    let any = tabs.iter().map(|t| t.0).find(home);
    Some(active).filter(home).or(any).map_or(Open::New, Open::Reuse)
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/tabs.rs"]
mod tests;
