use regex::Regex;
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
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

/// Resolve a CLI executable to a concrete path.
///
/// A GUI process launched from Explorer/Start does not reliably inherit
/// user-profile `PATH` entries — e.g. .NET global tools live in
/// `%USERPROFILE%\.dotnet\tools`, which is added to the *user* PATH and is
/// often absent from the environment a desktop app is launched with. A bare
/// `Command::new("pac")` then fails to resolve even though `pac` works in a
/// terminal. So check the tool's real install location(s) first, and only
/// fall back to the bare name (PATH lookup) when none exist on disk.
pub(crate) fn resolve_exe(bare: &str, candidates: &[PathBuf]) -> OsString {
    for c in candidates {
        if c.is_file() {
            return c.clone().into_os_string();
        }
    }
    OsString::from(bare)
}

/// The user's home directory (`%USERPROFILE%` / `$HOME`), if set.
pub(crate) fn tool_home() -> Option<PathBuf> {
    let key = if cfg!(target_os = "windows") {
        "USERPROFILE"
    } else {
        "HOME"
    };
    std::env::var_os(key).map(PathBuf::from)
}

/// pac is a .NET global tool, installed to `<home>/.dotnet/tools/pac[.exe]`.
fn pac_program() -> OsString {
    let mut candidates = Vec::new();
    if let Some(home) = tool_home() {
        let tools = home.join(".dotnet").join("tools");
        #[cfg(target_os = "windows")]
        candidates.push(tools.join("pac.exe"));
        #[cfg(not(target_os = "windows"))]
        candidates.push(tools.join("pac"));
    }
    resolve_exe(PAC_COMMAND, &candidates)
}

/// az installs to a fixed `wbin` directory under Program Files on Windows.
fn az_program() -> OsString {
    #[allow(unused_mut)]
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        candidates.push(PathBuf::from(
            r"C:\Program Files\Microsoft SDKs\Azure\CLI2\wbin\az.cmd",
        ));
        candidates.push(PathBuf::from(
            r"C:\Program Files (x86)\Microsoft SDKs\Azure\CLI2\wbin\az.cmd",
        ));
    }
    resolve_exe(AZ_COMMAND, &candidates)
}

fn run_az(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(az_program());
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
    let mut cmd = Command::new(pac_program());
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

// ponytail: run_az/run_pac keep their own spawn copy; only the new *_ok helpers share this.
fn spawn_cli(program: impl AsRef<OsStr>, args: &[&str], not_found_msg: &str) -> Result<std::process::Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            not_found_msg.to_string()
        } else {
            format!("Failed to run command: {}", e)
        }
    })
}

fn run_az_ok(args: &[&str]) -> Result<bool, String> {
    let out = spawn_cli(az_program(), args, "Azure CLI is not installed.")?;
    Ok(out.status.success())
}

fn run_pac_ok(args: &[&str]) -> Result<bool, String> {
    let out = spawn_cli(pac_program(), args, "Power Platform CLI is not installed.")?;
    Ok(out.status.success())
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

#[tauri::command]
pub fn az_verify_account(tenant_id: String) -> Result<bool, String> {
    run_az_ok(&["account", "get-access-token", "--tenant", &tenant_id, "--output", "none"])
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

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PacEnv {
    pub name: String,
    pub url: String,
}

fn parse_pac_environments(output: &str) -> Vec<PacEnv> {
    // Columns: Active(*)  Display Name  Environment ID(GUID)  Environment URL  Unique Name
    // Display Name may contain spaces / "(default)" / non-ASCII, so match non-greedy up to the GUID.
    let re = Regex::new(
        r"(?m)^(\*?)\s+(.+?)\s+[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\s+(https?://\S+)\s+\S+\s*$",
    )
    .unwrap();

    re.captures_iter(output)
        .map(|cap| {
            let name = cap[2]
                .trim()
                .trim_end_matches(" (default)")
                .to_string();
            PacEnv { name, url: cap[3].to_string() }
        })
        .collect()
}

#[tauri::command]
pub fn pac_list_environments() -> Result<Vec<PacEnv>, String> {
    let output = run_pac(&["org", "list"])?;
    Ok(parse_pac_environments(&output))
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

fn parse_pac_accounts(output: &str) -> Vec<PacAccount> {
    // ponytail: pinned to `pac auth list` column order with Environment Url LAST (verified against
    // pac 2.9.3, 2026-07-13). If a future pac version moves the URL mid-line, rows won't match and
    // this returns empty. Upgrade path: capture the email + first https:// token per line
    // position-independently instead of anchoring the URL to end-of-line.
    let re = Regex::new(r"(?m)^\[(\d+)\]\s+(\*?)\s+(\S+)\s+(.*?)\s+(\S+@\S+)\s+(\S+)\s+(\S+)\s+(.*?)\s+(https?://\S+)\s*$").unwrap();

    let mut accounts = Vec::new();
    for cap in re.captures_iter(output) {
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
    accounts
}

#[tauri::command]
pub fn pac_list_accounts() -> Result<Vec<PacAccount>, String> {
    let output = run_pac(&["auth", "list"])?;
    Ok(parse_pac_accounts(&output))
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
pub fn pac_update_profile(index: String, environment: String, name: String) -> Result<(), String> {
    run_pac(&["auth", "update", "--index", &index, "--environment", &environment, "--name", &name])?;
    Ok(())
}

// pac auth create takes no --index, so re-auth may add a NEW profile rather than refresh in
// place. After re-auth the fresh profile is active; a same user+url non-active profile is the
// stale one to remove.
// ponytail: matches on exact user + environment_url; revisit if pac normalizes URLs differently.
fn find_stale_duplicate(accounts: &[PacAccount], user: &str, environment_url: &str) -> Option<String> {
    accounts
        .iter()
        .find(|a| !a.is_active && a.user == user && a.environment_url == environment_url)
        .map(|a| a.index.clone())
}

#[tauri::command]
pub fn pac_reauth(environment_url: String) -> Result<(), String> {
    run_pac(&["auth", "create", "--environment", &environment_url])?;

    let accounts = parse_pac_accounts(&run_pac(&["auth", "list"])?);
    if let Some(active) = accounts.iter().find(|a| a.is_active) {
        if let Some(stale) = find_stale_duplicate(&accounts, &active.user, &active.environment_url) {
            let _ = run_pac(&["auth", "delete", "--index", &stale]);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn pac_verify_account(index: String) -> Result<bool, String> {
    let accounts = parse_pac_accounts(&run_pac(&["auth", "list"])?);
    let original = accounts.iter().find(|a| a.is_active).map(|a| a.index.clone());

    // Make the target profile active, then hit Dataverse to validate its token.
    run_pac(&["auth", "select", "--index", &index])?;
    let verdict = run_pac_ok(&["org", "who"]);

    // Always restore the previously active profile, even if the check failed.
    if let Some(orig) = &original {
        run_pac(&["auth", "select", "--index", orig])
            .map_err(|e| format!("token checked, but failed to restore active profile: {}", e))?;
    }

    verdict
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

#[cfg(test)]
mod tests {
    use super::*;

    const ORG_LIST_SAMPLE: &str = "Connected as user@example.com
Active Display Name                      Environment ID                       Environment URL                           Unique Name
       Crm Test                          11111111-1111-1111-1111-111111111111 https://example-test.crm4.dynamics.com/   unq111
*      ZOOZ-TECH (default)               22222222-2222-2222-2222-222222222222 https://example-prod.crm4.dynamics.com/    unq222
       סביבה בעברית            33333333-3333-3333-3333-333333333333 https://example-heb.crm4.dynamics.com/     unq333
";

    #[test]
    fn parses_pac_environments() {
        let envs = parse_pac_environments(ORG_LIST_SAMPLE);
        assert_eq!(envs.len(), 3, "header + connected line must be skipped");
        assert_eq!(envs[0].name, "Crm Test");
        assert_eq!(envs[0].url, "https://example-test.crm4.dynamics.com/");
        // active row: trailing " (default)" stripped from the suggested name
        assert_eq!(envs[1].name, "ZOOZ-TECH");
        assert_eq!(envs[1].url, "https://example-prod.crm4.dynamics.com/");
        // non-ASCII display names survive
        assert_eq!(envs[2].name, "סביבה בעברית");
    }

    const AUTH_LIST_SAMPLE: &str = "Index Active Kind      Name               User                                 Cloud  Type            Environment                       Environment Url
[1]          UNIVERSAL                    yossim@example.com                   Public OperatingSystem Env-A                             https://a.crm4.dynamics.com/
[11]  *      UNIVERSAL zooz-active        assafs@example.com                   Public User            ZOOZ-TECH (default)               https://prod.crm4.dynamics.com/
";

    #[test]
    fn parses_pac_accounts_and_finds_active() {
        let accts = parse_pac_accounts(AUTH_LIST_SAMPLE);
        assert_eq!(accts.len(), 2);
        let active = accts.iter().find(|a| a.is_active).expect("one active profile");
        assert_eq!(active.index, "11");
        assert_eq!(active.user, "assafs@example.com");
        assert_eq!(active.environment_url, "https://prod.crm4.dynamics.com/");
    }

    fn mk_acct(index: &str, is_active: bool, user: &str, url: &str) -> PacAccount {
        PacAccount {
            index: index.into(), is_active, kind: "UNIVERSAL".into(), name: String::new(),
            user: user.into(), cloud: "Public".into(), env_type: "User".into(),
            environment: "Env".into(), environment_url: url.into(),
        }
    }

    #[test]
    fn finds_stale_duplicate_of_reauthed_profile() {
        let accts = vec![
            mk_acct("3", false, "a@x.com", "https://prod.crm4.dynamics.com/"),   // stale dup
            mk_acct("12", true, "a@x.com", "https://prod.crm4.dynamics.com/"),   // fresh, active
            mk_acct("5", false, "b@y.com", "https://other.crm4.dynamics.com/"),  // unrelated
        ];
        assert_eq!(
            find_stale_duplicate(&accts, "a@x.com", "https://prod.crm4.dynamics.com/"),
            Some("3".to_string())
        );
    }

    #[test]
    fn no_stale_duplicate_when_only_active_matches() {
        let accts = vec![mk_acct("12", true, "a@x.com", "https://prod.crm4.dynamics.com/")];
        assert_eq!(find_stale_duplicate(&accts, "a@x.com", "https://prod.crm4.dynamics.com/"), None);
    }

    #[test]
    fn resolve_exe_prefers_existing_candidate_then_falls_back_to_path() {
        // A real file on disk (the test binary itself) wins over a missing one.
        let existing = std::env::current_exe().unwrap();
        let missing = PathBuf::from("/no/such/dir/pac.exe");
        assert_eq!(
            resolve_exe("pac", &[missing.clone(), existing.clone()]),
            existing.into_os_string()
        );

        // No candidate exists on disk -> fall back to the bare name for PATH lookup.
        assert_eq!(resolve_exe("pac", &[missing]), OsString::from("pac"));

        // No candidates at all -> bare name.
        assert_eq!(resolve_exe("node", &[]), OsString::from("node"));
    }
}

