mod commands;
mod mcp;
mod skills;

use commands::{
    check_cli, get_current_account, list_accounts, login, logout, open_url, set_default_account,
    pac_check_cli, pac_list_accounts, pac_list_environments, pac_login, pac_logout, pac_set_default_account,
    pac_update_profile, az_verify_account, pac_verify_account, pac_reauth,
};
use mcp::{
    mcp_check_node, mcp_check_server_update, mcp_get_config_snippet, mcp_register, mcp_status,
    mcp_sync_server, mcp_unregister, mcp_update_server,
};
use skills::{
    skill_export, skill_install, skill_open_folder, skill_status, skill_uninstall,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            check_cli,
            list_accounts,
            get_current_account,
            set_default_account,
            login,
            logout,
            open_url,
            pac_check_cli,
            pac_list_accounts,
            pac_list_environments,
            pac_login,
            pac_logout,
            pac_set_default_account,
            pac_update_profile,
            az_verify_account,
            pac_verify_account,
            pac_reauth,
            mcp_check_node,
            mcp_sync_server,
            mcp_register,
            mcp_unregister,
            mcp_status,
            mcp_get_config_snippet,
            mcp_check_server_update,
            mcp_update_server,
            skill_status,
            skill_install,
            skill_uninstall,
            skill_open_folder,
            skill_export,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
