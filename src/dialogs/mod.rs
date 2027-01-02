//! Every modal is a small type that owns its own state + keyboard behaviour and
//! returns an outcome enum from `handle()`; `App` owns all rendering and applies
//! the outcome.

pub mod command_dialog;
pub mod conflict_dialog;
pub mod copy_dialog;
pub mod copy_job;
pub mod delete_dialog;
pub mod delete_job;
pub mod editor_dialog;
pub mod extract_job;
pub mod help_dialogs;
pub mod info_dialog;
pub mod job;
pub mod link_dialog;
pub mod list_picker;
pub mod make_file_dialog;
pub mod mask_dialog;
pub mod mkdir_dialog;
pub mod open_job;
pub mod settings_dialog;
pub mod size_job;
pub mod text_field;
pub mod trash_job;
pub mod view_job;
