// the launcher is the window; a console behind it is debug-only noise
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod atomic;
mod auth;
mod catalog;
mod clips;
mod clip_storage;
mod clip_events;
mod commands;
mod cosmetics;
mod download;
mod economy;
mod editor;
mod error;
mod fabric;
mod filelock;
mod game;
mod hud;
mod highlights;
mod install;
mod java;
mod launch;
mod launchguard;
mod meta;
mod model;
mod modlock;
mod mods;
mod native_theme;
mod news;
mod obs;
mod obs_runtime;
mod offline;
mod packs;
mod paths;
mod performance;
mod portable;
mod pubg_events;
mod pubg_replay;
mod recorder;
mod replaymod;
mod ping;
mod shaders;
mod share;
mod social;
mod spec;
mod state;
mod store;
mod studio;
#[cfg(test)]
mod test_support;
mod version;
#[cfg(target_os = "linux")]
mod wayland_capture;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                paths::ensure_dir(&paths::root()).await?;
                paths::ensure_dir(&paths::shared()).await?;
                paths::ensure_dir(&paths::instances_dir()).await?;
                paths::ensure_dir(&paths::clips_dir()).await?;
                let state = state::AppState::load().await?;
                let theme = native_theme::theme_for(&state.settings.lock().await.theme);
                if let Some(window) = handle.get_webview_window("main") {
                    window
                        .set_theme(Some(theme))
                        .map_err(|err| error::Error::Invalid(err.to_string()))?;
                }
                handle.manage(state);
                pubg_events::set_app(handle.clone());
                recorder::watch(handle.clone()).await;
                clip_events::init(handle.clone());
                clip_storage::init(handle.clone());
                Ok::<(), error::Error>(())
            })?;
            clip_storage::start();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings_get,
            commands::settings_set,
            commands::java_detect,
            commands::system_memory_mb,
            commands::versions_manifest,
            commands::versions_cached,
            commands::instances_list,
            commands::instance_create,
            commands::instance_update,
            commands::instance_delete,
            commands::instance_install,
            commands::mods_available,
            commands::mods_list,
            commands::mod_toggle,
            commands::mod_favorite,
            commands::shaders_status,
            commands::shaders_install,
            commands::shaders_set_enabled,
            commands::cosmetics_catalog,
            commands::cosmetics_equipped,
            commands::cosmetics_equip,
            commands::hud_get,
            commands::hud_set,
            commands::hud_reset,
            commands::news_feed,
            commands::economy_wallet,
            commands::economy_transactions,
            commands::servers_list,
            commands::servers_save,
            commands::servers_ping,
            commands::auth_list,
            commands::auth_active,
            commands::auth_add_offline,
            commands::auth_select,
            commands::auth_remove,
            commands::auth_begin_device_code,
            commands::auth_poll,
            commands::auth_login_authcode,
            commands::auth_import_official,
            commands::auth_refresh,
            commands::launch,
            commands::launch_quickplay,
            commands::game_kill,
            commands::game_status,
            commands::game_log,
            social::clips_connection,
            social::clips_publish,
            social::clips_cancel,
            editor::clips_preview,
            editor::clips_preview_proxy,
            editor::clips_export,
            commands::clips_pin,
            commands::clips_storage_stats,
            commands::clips_cleanup,
            commands::clips_extract_event_clips,
            commands::clips_upload_holds,
            commands::clips_list,
            commands::clips_status,
            commands::clips_save,
            commands::clips_replay_start,
            commands::clips_replay_stop,
            commands::clips_delete,
            commands::clips_reveal,
            commands::clips_open,
            commands::clips_settings_get,
            commands::clips_settings_set,
            commands::clips_thumbnail,
            studio::studio_project_save,
            studio::studio_project_list,
            studio::studio_project_load,
            studio::studio_project_delete,
            studio::studio_recovery_save,
            studio::studio_recovery_load,
            studio::studio_recovery_clear,
            studio::studio_media_import,
            studio::studio_media_preview,
            studio::studio_proxy,
            studio::studio_peaks,
            studio::studio_frame,
            studio::studio_render,
            studio::studio_render_cancel,
            studio::studio_preview_trim,
            replaymod::replaymod_list,
            replaymod::replaymod_inspect,
            replaymod::replaymod_thumbnail,
            replaymod::replaymod_apply_preset,
            replaymod::replaymod_inject_highlights,
            replaymod::replaymod_send_to_studio,
            replaymod::replaymod_restore_camera,
            replaymod::replaymod_reveal,
            replaymod::replaymod_bridge_status,
            replaymod::replaymod_bridge_apply,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Fullmoon")
        .run(|_,event| if matches!(event, tauri::RunEvent::Exit) {
            tauri::async_runtime::block_on(recorder::finished());
        });
}
