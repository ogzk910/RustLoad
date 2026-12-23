pub mod app;
pub mod app_ui;
pub mod brand;
pub mod changelog;
pub mod chrome;
pub mod clipboard;
pub mod engine;
pub mod format;
pub mod i18n;
pub mod icons;
#[cfg(windows)]
pub mod install;
pub mod ipc;
pub mod model;
pub mod paths;
pub mod payload;
pub mod rail;
pub mod safety;
#[cfg(windows)]
pub mod setup_ui;
pub mod source;
pub mod startup;
pub mod store;
pub mod taskbar;
#[cfg(all(test, windows))]
pub(crate) static SNAPSHOT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) mod test_support;
pub mod theme;
pub mod tray;
#[cfg(windows)]
pub mod tray_menu;
pub mod tuning;
pub mod update;
