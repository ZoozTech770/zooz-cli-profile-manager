use regex::Regex;
use serde::{Deserialize, Serialize};
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[derive(Debug, Serialize, Deserialize)]
pub struct CliInfo {
    pub version: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AccountUser {
    pub name: String,
    #[serde(rename = "type")]
    pub user_type: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub cloud_name: Option<String>,
    pub home_tenant_id: Option<String>,
    pub id: String,
    pub is_default: bool,
    pub name: String,
    pub state: String,
    pub tenant_id: String,
    pub user: AccountUser,
}

#[cfg(target_os = "windows")]
const AZ_COMMAND: &str = "az.cmd";

#[cfg(not(target_os = "windows"))]
const AZ_COMMAND: &str = "az";

#[cfg(target_os = "windows")]
const PAC_COMMAND: &str = "pac";

#[cfg(not(target_os = "windows"))]
const PAC_COMMAND: &str = "pac";

fn run_az(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(AZ_COMMAND);
    cmd.args(args);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd.output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "Azure CLI is not installed. Please install it from https://aka.ms/installazurecli".to_string()
            } else {
                format!("Failed to run az command: {}", e)
            }
        })?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        Err(stderr)
    }
}

fn run_pac(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(PAC_COMMAND);
    cmd.args(args);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd.output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "Power Platform CLI is not installed. Please install it via 'dotnet tool install --global Microsoft.PowerApps.CLI.Tool'".to_string()
            } else {
                format!("Failed to run pac command: {}", e)
            }
        })?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        Err(stderr)
    }
}

// --- Azure CLI Commands ---

#[tauri::command]
pub fn check_cli() -> Result<CliInfo, String> {
    let output = run_az(&["version", "--output", "json"])?;
    let parsed: serde_json::Value = serde_json::from_str(&output)
        .map_err(|e| format!("Failed to parse az version output: {}", e))?;

    let version = parsed["azure-cli"]
        .as_str()
        .unwrap_or("unknown")
        .to_string();

    Ok(CliInfo { version })
}

#[tauri::command]
pub fn list_accounts() -> Result<Vec<Account>, String> {
    let output = run_az(&["account", "list", "--output", "json"])?;

    if output.trim().is_empty() {
        return Ok(vec![]);
    }

    let accounts: Vec<Account> = serde_json::from_str(&output)
        .map_err(|e| format!("Failed to parse account list: {}", e))?;

    Ok(accounts)
}

#[tauri::command]
pub fn get_current_account() -> Result<Account, String> {
    let output = run_az(&["account", "show", "--output", "json"])?;
    let account: Account = serde_json::from_str(&output)
        .map_err(|e| format!("Failed to parse current account: {}", e))?;
    Ok(account)
}

#[tauri::command]
pub fn set_default_account(subscription_id: String) -> Result<(), String> {
    run_az(&["account", "set", "--subscription", &subscription_id])?;
    Ok(())
}

#[tauri::command]
pub fn login(tenant: Option<String>) -> Result<Vec<Account>, String> {
    let output = match &tenant {
        Some(t) if !t.is_empty() => run_az(&["login", "--tenant", t, "--allow-no-subscriptions", "--output", "json"])?,
        _ => run_az(&["login", "--allow-no-subscriptions", "--output", "json"])?,
    };

    if output.trim().is_empty() {
        return Ok(vec![]);
    }

    let accounts: Vec<Account> = serde_json::from_str(&output)
        .map_err(|e| format!("Failed to parse login result: {}", e))?;
    Ok(accounts)
}

#[tauri::command]
pub fn logout(username: String) -> Result<(), String> {
    run_az(&["logout", "--username", &username])?;
    Ok(())
}

// --- PAC CLI Commands ---

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PacAccount {
    pub index: String,
    pub is_active: bool,
    pub kind: String,
    pub name: String,
    pub user: String,
    pub cloud: String,
    pub env_type: String,
    pub environment: String,
    pub environment_url: String,
}

#[tauri::command]
pub fn pac_check_cli() -> Result<CliInfo, String> {
    let output = run_pac(&["help"])?;
    let re = Regex::new(r"Version: (\S+)").unwrap();
    let version = re.captures(&output)
        .and_then(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or("Installed".to_string());
    Ok(CliInfo { version })
}

#[tauri::command]
pub fn pac_list_accounts() -> Result<Vec<PacAccount>, String> {
    let output = run_pac(&["auth", "list"])?;
    
    // Regex to match the columns:
    // [1]          UNIVERSAL                    yossim@zooz-tech.co.il               Public OperatingSystem PowerPagesDeveloper-112723-155114 https://org763b9134.crm4.dynamics.com/
    // Example regex: \[(\d+)\]\s+(\*?)\s+(\S+)\s+(.*?)\s+(\S+@\S+)\s+(\S+)\s+(\S+)\s+(.*?)\s+(https?://\S+)
    let re = Regex::new(r"(?m)^\[(\d+)\]\s+(\*?)\s+(\S+)\s+(.*?)\s+(\S+@\S+)\s+(\S+)\s+(\S+)\s+(.*?)\s+(https?://\S+)\s*$").unwrap();
    
    let mut accounts = Vec::new();
    for cap in re.captures_iter(&output) {
        accounts.push(PacAccount {
            index: cap[1].to_string(),
            is_active: &cap[2] == "*",
            kind: cap[3].to_string(),
            name: cap[4].trim().to_string(),
            user: cap[5].to_string(),
            cloud: cap[6].to_string(),
            env_type: cap[7].to_string(),
            environment: cap[8].trim().to_string(),
            environment_url: cap[9].to_string(),
        });
    }
    
    Ok(accounts)
}

#[tauri::command]
pub fn pac_set_default_account(index: String) -> Result<(), String> {
    run_pac(&["auth", "select", "--index", &index])?;
    Ok(())
}

#[tauri::command]
pub fn pac_login(tenant: Option<String>) -> Result<(), String> {
    match &tenant {
        Some(t) if !t.is_empty() => run_pac(&["auth", "create", "--tenant", t])?,
        _ => run_pac(&["auth", "create"])?,
    };
    Ok(())
}

#[tauri::command]
pub fn pac_logout(index: String) -> Result<(), String> {
    run_pac(&["auth", "delete", "--index", &index])?;
    Ok(())
}

/// Opens a URL in the user's default system browser.
///
/// Needed because the embedded webview does not hand `target="_blank"`
/// links off to the OS browser on its own.
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    // Only allow web links — never let the frontend launch arbitrary local handlers.
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http(s) URLs can be opened".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        // `start` needs an (empty) title argument before the URL.
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url.as_str()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

