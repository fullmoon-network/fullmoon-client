//! Mirror the launcher's CSS theme into the native window theme.
//!
//! The launcher paints its own controls from CSS, but WebKitGTK opens a GTK
//! menu for a `<select>`. GTK does not read `[data-theme]`; setting the Tauri
//! window theme updates the platform preference (on Linux, GTK's per-app
//! dark-theme flag) so native popups follow the chosen launcher theme.

use tauri::Theme;

pub fn theme_for(setting: &str) -> Theme {
    if setting == "light" {
        Theme::Light
    } else {
        Theme::Dark
    }
}

#[cfg(test)]
mod tests {
    use super::theme_for;
    use tauri::Theme;

    #[test]
    fn dark_and_unknown_launcher_themes_use_the_native_dark_variant() {
        assert_eq!(theme_for("dark"), Theme::Dark);
        assert_eq!(theme_for("system"), Theme::Dark);
        assert_eq!(theme_for(""), Theme::Dark);
    }

    #[test]
    fn light_launcher_theme_uses_the_native_light_variant() {
        assert_eq!(theme_for("light"), Theme::Light);
    }
}
