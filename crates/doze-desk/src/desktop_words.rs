//! What a desktop calls its own parts, for the sentences that name them: the place doze's item sits in, and the
//! program that shows folders. Macros, so a sentence stays one `&'static str` through `concat!`.

/// The place of doze's item: the menu bar on a Mac, the tray elsewhere.
#[cfg(target_os = "macos")]
#[macro_export]
macro_rules! menu_bar {
    () => {
        "menu bar"
    };
}

/// The place of doze's item: the menu bar on a Mac, the tray elsewhere.
#[cfg(not(target_os = "macos"))]
#[macro_export]
macro_rules! menu_bar {
    () => {
        "tray"
    };
}

/// What shows a folder: Finder on a Mac; elsewhere each desktop has its own.
#[cfg(target_os = "macos")]
#[macro_export]
macro_rules! file_manager {
    () => {
        "Finder"
    };
}

/// What shows a folder: Finder on a Mac; elsewhere each desktop has its own.
#[cfg(not(target_os = "macos"))]
#[macro_export]
macro_rules! file_manager {
    () => {
        "the file manager"
    };
}
