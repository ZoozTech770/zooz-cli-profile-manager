//! Power Platform MCP server integration.
//!
//! The app ships a bundled copy of the Power Platform MCP server (`server.mjs`)
//! as a Tauri resource. These commands let the UI:
//!   * detect whether Node.js (the server's runtime) is installed,
//!   * copy the bundled server into a stable per-user location,
//!   * register / unregister it in Claude Desktop's config, and
//!   * hand the user a copy-paste config snippet for any other MCP client.
//!
//! IMPORTANT: shipping the server with the app does NOT make it visible in
//! Claude (or any other tool). The client only loads servers listed in its own
//! config file, which is why `mcp_register` / the copy-paste snippet exist.

use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Manager};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// File name of the bundled server and its synced copy.
const SERVER_FILENAME: &str = "server.mjs";

/// Key under `mcpServers` in the client config. Kept stable so re-registering
/// updates the same entry instead of creating duplicates.
const MCP_SERVER_KEY: &str = "power-platform";

/// Command written into the client config. Plain `node` resolves on PATH on
/// every platform (including `node.exe` on Windows).
const NODE_CONFIG_COMMAND: &str = "node";

#[derive(Debug, Serialize)]
pub struct NodeInfo {
    pub installed: bool,
    pub version: String,
    /// Node 18+ — the server's minimum supported runtime.
    pub meets_minimum: bool,
}

#[derive(Debug, Serialize)]
pub struct McpStatus {
    pub node: NodeInfo,
    pub server_path: String,
    pub server_present: bool,
    pub registered_in_claude: bool,
    pub claude_config_path: String,
}

#[derive(Debug, Serialize)]
pub struct McpSnippet {
    pub server_key: String,
    pub config_path: String,
    pub snippet: String,
}

// ─────────────────────────────────────────────────────────────────────────
// Node detection
// ─────────────────────────────────────────────────────────────────────────

fn run_node_version() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    let program = "node.exe";
    #[cfg(not(target_os = "windows"))]
    let program = "node";

    let mut cmd = Command::new(program);
    cmd.arg("--version");

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Node.js is not installed".to_string()
        } else {
            format!("Failed to run node: {}", e)
        }
    })?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).to_string())
    }
}

/// Parse the major version from `node --version` output (e.g. `v20.11.1` → 20).
fn parse_node_major(v: &str) -> Option<u32> {
    v.trim()
        .trim_start_matches('v')
        .split('.')
        .next()?
        .parse::<u32>()
        .ok()
}

fn node_info() -> NodeInfo {
    match run_node_version() {
        Ok(v) => {
            let major = parse_node_major(&v).unwrap_or(0);
            NodeInfo {
                installed: true,
                version: v,
                meets_minimum: major >= 18,
            }
        }
        Err(_) => NodeInfo {
            installed: false,
            version: "Not installed".to_string(),
            meets_minimum: false,
        },
    }
}

#[tauri::command]
pub fn mcp_check_node() -> NodeInfo {
    node_info()
}

// ─────────────────────────────────────────────────────────────────────────
// Paths
// ─────────────────────────────────────────────────────────────────────────

/// Stable per-user location the client config points at. Survives app updates,
/// so the registered path never goes stale.
fn server_dest_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join(SERVER_FILENAME))
}

/// Where the bundled resource lands at runtime. Tauri preserves the relative
/// path declared in `bundle.resources`, but layouts have shifted across
/// versions, so probe the likely candidates.
fn bundled_server_path(app: &AppHandle) -> Result<PathBuf, String> {
    let res = app.path().resource_dir().map_err(|e| e.to_string())?;
    let candidates = [
        res.join("resources").join(SERVER_FILENAME),
        res.join(SERVER_FILENAME),
    ];
    for c in candidates.iter() {
        if c.exists() {
            return Ok(c.clone());
        }
    }
    // Canonical location, used for a clear error message when missing.
    Ok(res.join("resources").join(SERVER_FILENAME))
}

#[cfg(target_os = "windows")]
fn claude_config_path() -> Result<PathBuf, String> {
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA not set".to_string())?;
    Ok(PathBuf::from(appdata)
        .join("Claude")
        .join("claude_desktop_config.json"))
}

#[cfg(target_os = "macos")]
fn claude_config_path() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("Claude")
        .join("claude_desktop_config.json"))
}

#[cfg(target_os = "linux")]
fn claude_config_path() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("Claude")
        .join("claude_desktop_config.json"))
}

// ─────────────────────────────────────────────────────────────────────────
// Sync the bundled server into the stable location
// ─────────────────────────────────────────────────────────────────────────

/// Copy the bundled server to the per-user location, but only when the app
/// version changed (tracked by a `server.version` marker). Skipping when
/// unchanged avoids overwriting a copy that Claude may have open on Windows.
#[tauri::command]
pub fn mcp_sync_server(app: AppHandle) -> Result<String, String> {
    let src = bundled_server_path(&app)?;
    if !src.exists() {
        return Err(format!(
            "Bundled server not found at {}. (In `tauri dev` resources aren't staged — test with a real build.)",
            src.display()
        ));
    }

    let dest = server_dest_path(&app)?;
    let marker = dest
        .parent()
        .map(|p| p.join("server.version"))
        .ok_or_else(|| "Could not resolve app data directory".to_string())?;
    let current = app.package_info().version.to_string();

    let up_to_date = dest.exists()
        && fs::read_to_string(&marker)
            .map(|s| s.trim() == current)
            .unwrap_or(false);

    if !up_to_date {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&src, &dest).map_err(|e| {
            format!(
                "Could not update the bundled server ({}). If it is running in Claude, fully quit Claude and reopen this app.",
                e
            )
        })?;
        let _ = fs::write(&marker, &current);
    }

    Ok(dest.to_string_lossy().to_string())
}

// ─────────────────────────────────────────────────────────────────────────
// Config read / merge / write (merge helpers are pure & unit-tested)
// ─────────────────────────────────────────────────────────────────────────

fn server_entry(server_path: &str) -> Value {
    json!({
        "command": NODE_CONFIG_COMMAND,
        "args": [server_path]
    })
}

/// Insert/replace our entry under `mcpServers`, preserving everything else in
/// the file (other servers, unrelated top-level keys).
fn upsert_mcp_entry(root: &mut Value, key: &str, entry: Value) {
    if !root.is_object() {
        *root = json!({});
    }
    let obj = root.as_object_mut().unwrap();
    let servers = obj.entry("mcpServers").or_insert_with(|| json!({}));
    if !servers.is_object() {
        *servers = json!({});
    }
    servers
        .as_object_mut()
        .unwrap()
        .insert(key.to_string(), entry);
}

/// Remove our entry. Returns whether it was present.
fn remove_mcp_entry(root: &mut Value, key: &str) -> bool {
    root.get_mut("mcpServers")
        .and_then(|v| v.as_object_mut())
        .map(|servers| servers.remove(key).is_some())
        .unwrap_or(false)
}

fn read_config(path: &PathBuf) -> Result<Value, String> {
    if !path.exists() {
        return Ok(json!({}));
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&text)
        .map_err(|e| format!("Claude config exists but is not valid JSON: {}", e))
}

fn write_config(path: &PathBuf, root: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(root).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

// ─────────────────────────────────────────────────────────────────────────
// Commands the UI calls
// ─────────────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn mcp_register(app: AppHandle) -> Result<String, String> {
    // Make sure the server file is in place before pointing the config at it.
    let server_path = mcp_sync_server(app.clone())?;
    let cfg_path = claude_config_path()?;
    let mut root = read_config(&cfg_path)?;
    upsert_mcp_entry(&mut root, MCP_SERVER_KEY, server_entry(&server_path));
    write_config(&cfg_path, &root)?;
    Ok(cfg_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn mcp_unregister() -> Result<bool, String> {
    let cfg_path = claude_config_path()?;
    if !cfg_path.exists() {
        return Ok(false);
    }
    let mut root = read_config(&cfg_path)?;
    let removed = remove_mcp_entry(&mut root, MCP_SERVER_KEY);
    if removed {
        write_config(&cfg_path, &root)?;
    }
    Ok(removed)
}

#[tauri::command]
pub fn mcp_status(app: AppHandle) -> McpStatus {
    let dest = server_dest_path(&app).ok();
    let server_present = dest.as_ref().map(|p| p.exists()).unwrap_or(false);
    let server_path = dest
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let cfg_path = claude_config_path().unwrap_or_default();
    let registered = read_config(&cfg_path)
        .ok()
        .and_then(|root| {
            root.get("mcpServers")
                .and_then(|s| s.get(MCP_SERVER_KEY))
                .cloned()
        })
        .is_some();

    McpStatus {
        node: node_info(),
        server_path,
        server_present,
        registered_in_claude: registered,
        claude_config_path: cfg_path.to_string_lossy().to_string(),
    }
}

/// Build the copy-paste snippet for manual install into any MCP client. Syncs
/// the server first (best effort) so the embedded path is real.
#[tauri::command]
pub fn mcp_get_config_snippet(app: AppHandle) -> Result<McpSnippet, String> {
    let server_path = match mcp_sync_server(app.clone()) {
        Ok(p) => p,
        Err(_) => server_dest_path(&app)?.to_string_lossy().to_string(),
    };
    let snippet_val = json!({
        "mcpServers": {
            MCP_SERVER_KEY: server_entry(&server_path)
        }
    });
    let snippet = serde_json::to_string_pretty(&snippet_val).map_err(|e| e.to_string())?;
    Ok(McpSnippet {
        server_key: MCP_SERVER_KEY.to_string(),
        config_path: claude_config_path()?.to_string_lossy().to_string(),
        snippet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_into_empty_object() {
        let mut root = json!({});
        upsert_mcp_entry(&mut root, "power-platform", server_entry("C:/x/server.mjs"));
        assert_eq!(root["mcpServers"]["power-platform"]["command"], "node");
        assert_eq!(
            root["mcpServers"]["power-platform"]["args"][0],
            "C:/x/server.mjs"
        );
    }

    #[test]
    fn upsert_preserves_other_servers_and_keys() {
        let mut root = json!({
            "mcpServers": { "other": { "command": "foo" } },
            "globalShortcut": "Ctrl+Space"
        });
        upsert_mcp_entry(&mut root, "power-platform", server_entry("/p/server.mjs"));
        assert_eq!(root["mcpServers"]["other"]["command"], "foo");
        assert_eq!(root["globalShortcut"], "Ctrl+Space");
        assert_eq!(root["mcpServers"]["power-platform"]["command"], "node");
    }

    #[test]
    fn upsert_replaces_existing_entry() {
        let mut root = json!({
            "mcpServers": { "power-platform": { "command": "old", "args": ["stale"] } }
        });
        upsert_mcp_entry(&mut root, "power-platform", server_entry("/new/server.mjs"));
        assert_eq!(root["mcpServers"]["power-platform"]["args"][0], "/new/server.mjs");
    }

    #[test]
    fn upsert_recovers_from_non_object_mcpservers() {
        let mut root = json!({ "mcpServers": "garbage" });
        upsert_mcp_entry(&mut root, "power-platform", server_entry("/p/server.mjs"));
        assert!(root["mcpServers"].is_object());
        assert_eq!(root["mcpServers"]["power-platform"]["command"], "node");
    }

    #[test]
    fn remove_entry_reports_presence() {
        let mut root = json!({
            "mcpServers": { "power-platform": { "command": "node" }, "other": {} }
        });
        assert!(remove_mcp_entry(&mut root, "power-platform"));
        assert!(root["mcpServers"].get("power-platform").is_none());
        assert!(root["mcpServers"].get("other").is_some());
        // second removal is a no-op
        assert!(!remove_mcp_entry(&mut root, "power-platform"));
    }

    #[test]
    fn parse_node_major_handles_variants() {
        assert_eq!(parse_node_major("v20.11.1"), Some(20));
        assert_eq!(parse_node_major("18.0.0"), Some(18));
        assert_eq!(parse_node_major(" v16.20.2 "), Some(16));
        assert_eq!(parse_node_major("not-a-version"), None);
    }
}
