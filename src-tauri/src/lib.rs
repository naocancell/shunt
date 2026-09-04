pub mod commands;
pub mod git;

/// 启动并运行 Tauri 桌面端后端服务
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::open_repository,
            commands::scan_repositories,
            commands::get_branches,
            commands::get_status,
            commands::stage_files,
            commands::unstage_files,
            commands::stage_all,
            commands::unstage_all,
            commands::discard_changes,
            commands::commit,
            commands::get_file_diff,
            commands::get_commit_history,
            commands::get_commit_details,
            commands::checkout_branch,
            commands::create_branch,
            commands::delete_branch,
            commands::get_remotes,
            commands::git_push,
            commands::git_pull,
            commands::git_fetch,
            commands::stash_save,
            commands::stash_pop,
            commands::stash_list,
        ])
        .run(tauri::generate_context!())
        .expect("运行 Tauri 桌面应用时发生异常");
}
