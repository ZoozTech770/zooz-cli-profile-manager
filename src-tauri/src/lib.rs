mod commands;

use commands::{
    check_cli, get_current_account, list_accounts, login, logout, open_url, set_default_account,
    pac_check_cli, pac_list_accounts, pac_login, pac_logout, pac_set_default_account,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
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
            pac_login,
            pac_logout,
            pac_set_default_account,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
