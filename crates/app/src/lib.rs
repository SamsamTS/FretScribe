//! FretScribe application: pure logic modules (testable without a window) used by the eframe shell.

pub mod autosave;
pub mod editor;
pub mod export_form;
pub mod form;
pub mod form_ui;
pub mod harmony;
pub mod home;
pub mod import_form;
pub mod instance;
pub mod jobs;
pub mod loader;
pub mod luts;
pub mod paths;
pub mod player_sync;
pub mod session;
pub mod settings;
pub mod store;
pub mod tabs;
pub mod toolbar;
pub mod writer;

/// What the editor asks the shell to do (dialogs and screen changes live there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    AddTrack,
    Save,
    SaveAs,
    /// Asks for a notation file and opens the import form.
    ImportPick,
    /// Opens the export form.
    ExportForm,
    /// The form was confirmed: ask for the file and write it.
    Export,
}
pub mod app;
