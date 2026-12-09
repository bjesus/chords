mod config;
mod data;
mod music;
mod ui;

use std::sync::Arc;

use libadwaita as adw;
use libadwaita::prelude::*;

use data::cache::Cache;
use ui::window::Window;

/// Entry point shared by both desktop binaries and the Android wrapper.
pub fn run() {
    // On Windows, set up GTK data paths relative to the executable BEFORE GTK
    // initialises, so themes, schemas, and pixbuf loaders are discovered.
    #[cfg(target_os = "windows")]
    let exe_dir = setup_windows_env();
    #[cfg(not(target_os = "windows"))]
    let _exe_dir: Option<std::path::PathBuf> = None;

    // Point GSettings at our local compiled schemas (for cargo run without install)
    #[cfg(all(not(target_os = "windows"), not(target_os = "android")))]
    {
        let manifest_dir = env!("CARGO_MANIFEST_DIR");
        let schema_dir = format!("{}/data", manifest_dir);
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &schema_dir);
    }

    // Initialize the async runtime for reqwest
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to create tokio runtime");

    let _guard = rt.enter();

    gtk4::glib::set_application_name("Chords");

    let app = adw::Application::builder()
        .application_id("io.github.bjesus.Chords")
        .build();

    app.connect_activate(move |app| {
        // Register icon search paths
        #[cfg(not(target_os = "android"))]
        if let Some(display) = gtk4::gdk::Display::default() {
            let theme = gtk4::IconTheme::for_display(&display);

            // Dev build: source tree icons
            #[cfg(not(target_os = "windows"))]
            theme.add_search_path(&format!("{}/data/icons", env!("CARGO_MANIFEST_DIR")));

            // Windows bundle: icons next to the exe
            #[cfg(target_os = "windows")]
            if let Some(ref dir) = exe_dir {
                theme.add_search_path(dir.join("share").join("icons"));
            }
        }

        #[cfg(target_os = "android")]
        if std::env::var_os("XDG_DATA_HOME").is_none() {
            std::env::set_var("XDG_DATA_HOME", gtk4::glib::user_data_dir());
        }

        let cache = match Cache::open() {
            Ok(c) => Arc::new(c),
            Err(e) => {
                eprintln!("Failed to open cache: {}", e);
                Arc::new(Cache::open().expect("Failed to create even in-memory cache"))
            }
        };

        let win = Window::new(app, cache);
        win.window.present();
    });

    // On Android, argv is not passed from Java; pass empty args to g_application_run.
    #[cfg(target_os = "android")]
    app.run_with_args(&[] as &[&str]);
    #[cfg(not(target_os = "android"))]
    app.run();
}

/// C-callable entry point invoked by the Android Meson stub (`android_main.c`).
#[no_mangle]
pub extern "C" fn chords_android_main() -> std::ffi::c_int {
    run();
    0
}

/// Set GTK-related environment variables to point at bundled data next to the
/// executable. Must be called BEFORE GTK is initialised (before `app.run()`).
/// Returns the directory containing `chords.exe`.
#[cfg(target_os = "windows")]
fn setup_windows_env() -> Option<std::path::PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))?;

    let share_dir = exe_dir.join("share");
    let lib_dir = exe_dir.join("lib");

    // Force Cairo renderer — GPU shader compilation fails on many Windows drivers
    std::env::set_var("GSK_RENDERER", "cairo");

    // GTK / GLib data root (themes, icons, locale …)
    std::env::set_var("XDG_DATA_DIRS", &share_dir);

    // GSettings schemas
    std::env::set_var(
        "GSETTINGS_SCHEMA_DIR",
        share_dir.join("glib-2.0").join("schemas"),
    );

    // GDK pixbuf loaders cache (relative paths, works on any machine)
    let loaders = lib_dir
        .join("gdk-pixbuf-2.0")
        .join("2.10.0")
        .join("loaders.cache");
    if loaders.exists() {
        std::env::set_var("GDK_PIXBUF_MODULE_FILE", &loaders);
    }

    // fontconfig: use bundled fonts.conf that points at Windows system fonts
    let fonts_conf = share_dir.join("fonts").join("fonts.conf");
    if fonts_conf.exists() {
        std::env::set_var("FONTCONFIG_FILE", &fonts_conf);
    }

    Some(exe_dir)
}
