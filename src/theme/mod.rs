//! The dotfiles theme: Material 3 shapes (m3.css) plus the live matugen
//! palette that illogical-impulse writes on every wallpaper change.
//!
//! GTK reads `~/.config/gtk-4.0/gtk.css` (also written by matugen) only at
//! startup, so the palette is read from the shell's `colors.json` instead and
//! reapplied whenever that file changes.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use gio::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::{Map, Value};

/// Overrides where the palette is read from.
const PALETTE_ENV_VAR: &str = "RIFF_MATUGEN_COLORS";
const PALETTE_RELATIVE_PATH: &str = "quickshell/user/generated/colors.json";
/// Above components' CSS (added at APPLICATION priority, later than this).
const SHAPES_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 10;
/// Above the user's gtk.css, which goes stale after a wallpaper change.
const PALETTE_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 10;
const RELOAD_DEBOUNCE: Duration = Duration::from_millis(150);

/// libadwaita color name → matugen role.
const ADWAITA_COLORS: &[(&str, &str)] = &[
    ("accent_color", "primary"),
    ("accent_bg_color", "primary"),
    ("accent_fg_color", "on_primary"),
    ("window_bg_color", "background"),
    ("window_fg_color", "on_background"),
    ("view_bg_color", "surface_container_low"),
    ("view_fg_color", "on_surface"),
    ("headerbar_bg_color", "surface_container_low"),
    ("headerbar_fg_color", "on_surface"),
    ("headerbar_backdrop_color", "surface_container_low"),
    ("sidebar_bg_color", "background"),
    ("sidebar_fg_color", "on_background"),
    ("sidebar_backdrop_color", "background"),
    // The navigation drawer is a sidebar nested in the queue's split view,
    // which libadwaita paints with the secondary sidebar colors.
    ("secondary_sidebar_bg_color", "background"),
    ("secondary_sidebar_fg_color", "on_background"),
    ("secondary_sidebar_backdrop_color", "background"),
    ("sidebar_border_color", "background"),
    ("secondary_sidebar_border_color", "background"),
    ("card_bg_color", "surface_container"),
    ("card_fg_color", "on_surface"),
    ("popover_bg_color", "surface_container"),
    ("popover_fg_color", "on_surface"),
    ("dialog_bg_color", "surface_container_high"),
    ("dialog_fg_color", "on_surface"),
    ("thumbnail_bg_color", "surface_container"),
    ("thumbnail_fg_color", "on_surface"),
    ("destructive_color", "error"),
    ("destructive_bg_color", "error"),
    ("destructive_fg_color", "on_error"),
    ("error_color", "error"),
    ("error_bg_color", "error"),
    ("error_fg_color", "on_error"),
];

/// Extra colors used by m3.css, with no libadwaita equivalent.
const M3_COLORS: &[(&str, &str)] = &[
    ("m3_background", "background"),
    ("m3_primary", "primary"),
    ("m3_on_primary", "on_primary"),
    ("m3_primary_container", "primary_container"),
    ("m3_on_primary_container", "on_primary_container"),
    ("m3_on_surface_variant", "on_surface_variant"),
    ("m3_outline", "outline"),
    ("m3_inverse_surface", "inverse_surface"),
    ("m3_inverse_on_surface", "inverse_on_surface"),
    ("m3_secondary_container", "secondary_container"),
    ("m3_on_secondary_container", "on_secondary_container"),
    ("m3_surface_container_low", "surface_container_low"),
    ("m3_surface_container", "surface_container"),
    ("m3_surface_container_high", "surface_container_high"),
    ("m3_surface_container_highest", "surface_container_highest"),
    ("m3_outline_variant", "outline_variant"),
];

thread_local! {
    static STATE: RefCell<Option<ThemeState>> = const { RefCell::new(None) };
}

struct ThemeState {
    palette: gtk::CssProvider,
    path: PathBuf,
    _monitor: Option<gio::FileMonitor>,
    pending_reload: Option<glib::SourceId>,
}

fn is_hex_color(value: &str) -> bool {
    let digits = value.strip_prefix('#').unwrap_or("");
    matches!(digits.len(), 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// Builds the palette stylesheet. Only `#rrggbb[aa]` values are accepted, so
/// the file cannot inject arbitrary CSS. Missing roles are left out and keep
/// their libadwaita defaults.
pub fn palette_css(colors: &Map<String, Value>) -> String {
    let role = |name: &str| {
        colors
            .get(name)
            .and_then(Value::as_str)
            .filter(|v| is_hex_color(v))
    };
    let mut defines = String::new();
    let mut variables = String::new();
    for (adw_name, matugen_role) in ADWAITA_COLORS {
        if let Some(value) = role(matugen_role) {
            defines.push_str(&format!("@define-color {adw_name} {value};\n"));
            variables.push_str(&format!("  --{}: {value};\n", adw_name.replace('_', "-")));
        }
    }
    for (name, matugen_role) in M3_COLORS {
        if let Some(value) = role(matugen_role) {
            defines.push_str(&format!("@define-color {name} {value};\n"));
        }
    }
    if variables.is_empty() {
        return defines;
    }
    format!("{defines}\n:root {{\n{variables}}}\n")
}

fn palette_path() -> PathBuf {
    if let Some(path) = std::env::var_os(PALETTE_ENV_VAR) {
        return PathBuf::from(path);
    }
    glib::user_state_dir().join(PALETTE_RELATIVE_PATH)
}

fn load_palette(provider: &gtk::CssProvider, path: &PathBuf) {
    let css = match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Map<String, Value>>(&bytes) {
            Ok(colors) => palette_css(&colors),
            Err(e) => {
                // matugen may be halfway through writing; the next change
                // event reloads it.
                warn!("Ignoring unreadable palette {}: {e}", path.display());
                return;
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            debug!("No matugen palette at {}", path.display());
            String::new()
        }
        Err(e) => {
            warn!("Could not read palette {}: {e}", path.display());
            return;
        }
    };
    provider.load_from_string(&css);
}

fn schedule_reload() {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(state) = state.as_mut() else { return };
        if let Some(pending) = state.pending_reload.take() {
            pending.remove();
        }
        state.pending_reload = Some(glib::timeout_add_local_once(RELOAD_DEBOUNCE, || {
            STATE.with(|state| {
                let mut state = state.borrow_mut();
                if let Some(state) = state.as_mut() {
                    state.pending_reload = None;
                    load_palette(&state.palette, &state.path);
                }
            });
        }));
    });
}

pub fn install(display: &gdk::Display) {
    let shapes = gtk::CssProvider::new();
    shapes.load_from_resource("/dev/diegovsky/Riff/theme/m3.css");
    gtk::style_context_add_provider_for_display(display, &shapes, SHAPES_PRIORITY);

    let palette = gtk::CssProvider::new();
    let path = palette_path();
    load_palette(&palette, &path);
    gtk::style_context_add_provider_for_display(display, &palette, PALETTE_PRIORITY);

    // Watching the file (not just its directory) with WATCH_MOVES also
    // catches writes done through a rename.
    let monitor = gio::File::for_path(&path)
        .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        .map_err(|e| warn!("Cannot watch {} for palette changes: {e}", path.display()))
        .ok();
    if let Some(monitor) = &monitor {
        monitor.connect_changed(|_, _, _, event| {
            use gio::FileMonitorEvent::*;
            if matches!(
                event,
                ChangesDoneHint | Created | Deleted | MovedIn | Renamed | Changed
            ) {
                schedule_reload();
            }
        });
    }

    STATE.with(|state| {
        state.replace(Some(ThemeState {
            palette,
            path,
            _monitor: monitor,
            pending_reload: None,
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(pairs: &[(&str, &str)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), Value::String(v.to_string())))
            .collect()
    }

    #[test]
    fn maps_matugen_roles_to_adwaita_and_m3_colors() {
        let css = palette_css(&colors(&[
            ("primary", "#cdc4ca"),
            ("on_primary", "#342f34"),
            ("background", "#141313"),
            ("surface_container_low", "#1c1b1c"),
            ("outline", "#968f94"),
        ]));
        assert!(css.contains("@define-color accent_bg_color #cdc4ca;"));
        assert!(css.contains("@define-color accent_fg_color #342f34;"));
        assert!(css.contains("@define-color window_bg_color #141313;"));
        // ii layers: the sidebar sits on the window, views on panels.
        assert!(css.contains("@define-color sidebar_bg_color #141313;"));
        assert!(css.contains("@define-color view_bg_color #1c1b1c;"));
        assert!(css.contains("@define-color m3_outline #968f94;"));
        assert!(css.contains("@define-color m3_primary #cdc4ca;"));
        assert!(css.contains("@define-color m3_surface_container_low #1c1b1c;"));
        assert!(css.contains("  --accent-bg-color: #cdc4ca;"));
        assert!(css.contains("  --window-bg-color: #141313;"));
        // Roles absent from the file are not emitted.
        assert!(!css.contains("card_bg_color"));
    }

    #[test]
    fn rejects_values_that_are_not_hex_colors() {
        let css = palette_css(&colors(&[
            ("primary", "red; } * { color: red"),
            ("on_primary", "#12345"),
            ("background", "#ABCDEF80"),
        ]));
        assert!(!css.contains("red"));
        assert!(!css.contains("#12345;"));
        assert!(css.contains("@define-color window_bg_color #ABCDEF80;"));
    }

    #[test]
    fn empty_palette_yields_no_rules() {
        assert_eq!(palette_css(&Map::new()), "");
    }
}
