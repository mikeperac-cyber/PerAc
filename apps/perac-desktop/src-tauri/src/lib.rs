pub mod commands;
pub mod state;
pub mod tray;
pub mod watcher;

use state::AppState;
use tauri::Manager;

/// Launches the PerAc Tauri desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::load_default();

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(app_state)
        .setup(|app| {
            tray::setup(app)?;
            watcher::start(
                app.handle().clone(),
                app.state::<AppState>().inner().clone(),
            );
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_workspace_status,
            commands::init_workspace,
            commands::select_workspace,
            commands::get_settings,
            commands::save_settings,
            commands::get_overview,
            commands::list_catalogue,
            commands::set_asset_status,
            commands::set_profile_membership,
            commands::import_skill,
            commands::open_in_editor,
            commands::sync_harnesses,
            commands::repair_harnesses,
            commands::list_ollama_models,
            commands::list_eval_suite,
            commands::run_route,
            commands::run_eval,
            commands::override_eval_verdict,
            commands::get_usage_and_prune,
            commands::apply_prune,
            commands::get_guide,
            commands::recommend_for_task,
            commands::propose_evolution,
            commands::apply_evolution,
            commands::list_evolution_history,
            commands::rollback_evolution,
            commands::mine_prompt_gaps,
            commands::sync_plugin,
            commands::create_asset,
            commands::preview_asset_budget,
            commands::list_provider_models,
            commands::run_audit,
            commands::preview_import,
            commands::apply_import,
            commands::export_pack,
            commands::detect_project,
            commands::sync_project,
            commands::get_hooks_status,
            commands::install_hooks,
            commands::list_history,
            commands::list_telemetry_events,
            commands::generate_report,
        ])
        .run(tauri::generate_context!())
        .expect("error while running PerAc desktop application");
}
