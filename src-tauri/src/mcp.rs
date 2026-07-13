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

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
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

/// Marker file (next to the synced server) holding the MCP server version
/// currently applied — whether it came from the bundle or a signed download.
const SERVER_VERSION_MARKER: &str = "mcp-server.version";

/// Version of the `server.mjs` bundled into THIS app build. Bump when vendoring
/// a newer server so first-run / app-update installs reflect the right version.
const BUNDLED_SERVER_VERSION: &str = "1.0.0";

/// Public signed-update feed (Azure Blob). Holds `server-manifest.json`,
/// `server.mjs`, and `server.mjs.sig`.
const MCP_SERVER_FEED_BASE: &str =
    "https://stzooztechautoresourcema.blob.core.windows.net/releases/mcp-server";

/// minisign public key (base64 — same as the Tauri updater pubkey) used to
/// verify a downloaded `server.mjs` BEFORE it is ever executed. Code that fails
/// this check is discarded.
const UPDATER_PUBKEY_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDM3QTU0RDE3RkE0RDNEN0QKUldSOVBVMzZGMDJsTjA4aURmV0hIZHEvRlJoRmRBKzRyRHZMN1ZOMDRBZHNrV1pmV2syWlZ6RUQK";

#[derive(Debug, Serialize)]
pub struct NodeInfo {
    pub installed: bool,
    pub version: String,
    /// Node 18+ — the server's minimum supported runtime.
    pub meets_minimum: bool,
}

#[derive(Debug, Serialize)]
pub struct ClaudeTargetStatus {
    /// "Claude Code" / "Claude Desktop".
    pub label: String,
    /// The config file this target reads/writes.
    pub path: String,
    /// Whether that product appears installed on this machine.
    pub present: bool,
    /// Whether our server is currently registered in it.
    pub registered: bool,
}

#[derive(Debug, Serialize)]
pub struct McpStatus {
    pub node: NodeInfo,
    pub server_path: String,
    pub server_present: bool,
    pub server_version: String,
    /// Aggregate: registered in at least one target.
    pub registered_in_claude: bool,
    /// Per-product registration status (Claude Code, Claude Desktop).
    pub targets: Vec<ClaudeTargetStatus>,
}

#[derive(Debug, Serialize)]
pub struct McpSnippet {
    pub server_key: String,
    pub config_path: String,
    pub snippet: String,
}

#[derive(Debug, Deserialize)]
struct ServerManifest {
    version: String,
    sha256: String,
}

#[derive(Debug, Serialize)]
pub struct ServerUpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    /// false when the feed couldn't be reached/parsed — the UI shows "couldn't
    /// check" rather than treating it as an error.
    pub checked: bool,
    pub message: String,
}

// ─────────────────────────────────────────────────────────────────────────
// Node detection
// ─────────────────────────────────────────────────────────────────────────

/// Resolve the Node.js executable. Like the CLI tools, a desktop app launched
/// from Explorer may not inherit user-profile PATH entries, so probe the common
/// install location first and fall back to a bare PATH lookup.
fn node_program() -> std::ffi::OsString {
    #[allow(unused_mut)]
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        candidates.push(PathBuf::from(r"C:\Program Files\nodejs\node.exe"));
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            candidates.push(PathBuf::from(pf).join("nodejs").join("node.exe"));
        }
    }
    let bare = if cfg!(target_os = "windows") { "node.exe" } else { "node" };
    crate::commands::resolve_exe(bare, &candidates)
}

fn run_node_version() -> Result<String, String> {
    let mut cmd = Command::new(node_program());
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

/// User home directory (`%USERPROFILE%` / `$HOME`).
fn home_dir() -> Option<PathBuf> {
    let key = if cfg!(target_os = "windows") {
        "USERPROFILE"
    } else {
        "HOME"
    };
    std::env::var_os(key).map(PathBuf::from)
}

/// Pure computation of Claude Code's user config file, so it's unit-testable
/// without mutating process env. With `CLAUDE_CONFIG_DIR` set, the config lives
/// at `$CLAUDE_CONFIG_DIR/.claude.json`; otherwise at `~/.claude.json`.
fn code_config_path_from(config_dir_env: Option<&OsStr>, home: &Path) -> PathBuf {
    match config_dir_env {
        Some(d) if !d.is_empty() => PathBuf::from(d).join(".claude.json"),
        _ => home.join(".claude.json"),
    }
}

/// Claude Code's user-scope MCP config file (honors `CLAUDE_CONFIG_DIR`).
fn claude_code_config_path() -> Option<PathBuf> {
    let home = home_dir()?;
    Some(code_config_path_from(
        std::env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
        &home,
    ))
}

/// Claude Code's config directory (`$CLAUDE_CONFIG_DIR` or `~/.claude`) — the
/// parent of `skills/`, `agents/`, `settings.json`, etc.
pub(crate) fn claude_config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    home_dir().map(|h| h.join(".claude"))
}

/// Claude Desktop's MCP config file (a different app from Claude Code).
fn claude_desktop_config_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|appdata| {
            PathBuf::from(appdata)
                .join("Claude")
                .join("claude_desktop_config.json")
        })
    }
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("Claude")
                .join("claude_desktop_config.json")
        })
    }
    #[cfg(target_os = "linux")]
    {
        home_dir().map(|h| {
            h.join(".config")
                .join("Claude")
                .join("claude_desktop_config.json")
        })
    }
}

/// The Claude products we try to register into, in priority order.
/// Skips a product whose config path can't be resolved on this OS.
fn claude_targets() -> Vec<(&'static str, PathBuf)> {
    let mut targets = Vec::new();
    if let Some(code) = claude_code_config_path() {
        targets.push(("Claude Code", code));
    }
    if let Some(desktop) = claude_desktop_config_path() {
        targets.push(("Claude Desktop", desktop));
    }
    targets
}

/// Whether Claude Desktop (the Electron app) is actually installed.
///
/// The `%APPDATA%\Claude` config folder and `claude_desktop_config.json` persist
/// after an uninstall (and can be created by Claude-in-Chrome / Claude Code
/// integrations), so their presence does NOT prove Desktop is installed. Check
/// the real app install location instead.
fn claude_desktop_installed() -> bool {
    #[cfg(target_os = "windows")]
    {
        // Squirrel installs to %LOCALAPPDATA%\AnthropicClaude\.
        std::env::var_os("LOCALAPPDATA")
            .map(|l| PathBuf::from(l).join("AnthropicClaude").is_dir())
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        Path::new("/Applications/Claude.app").exists()
    }
    #[cfg(target_os = "linux")]
    {
        false // No official Claude Desktop build for Linux.
    }
}

/// Whether a product is actually installed (not just leftover config data).
fn target_present(label: &str, path: &Path) -> bool {
    match label {
        // Claude Code is a CLI; its config file or dir is a reliable signal.
        "Claude Code" => path.exists() || claude_config_dir().map(|d| d.exists()).unwrap_or(false),
        // Claude Desktop: only a real app install counts (config folder lingers
        // after uninstall).
        "Claude Desktop" => claude_desktop_installed(),
        _ => path.exists(),
    }
}

// ─────────────────────────────────────────────────────────────────────────
// Server version tracking + sync of the bundled server
// ─────────────────────────────────────────────────────────────────────────

fn server_version_marker(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join(SERVER_VERSION_MARKER))
}

/// The MCP server version currently applied (bundled or downloaded), if known.
fn applied_server_version(app: &AppHandle) -> Option<String> {
    let marker = server_version_marker(app).ok()?;
    let v = fs::read_to_string(marker).ok()?.trim().to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

fn set_applied_server_version(app: &AppHandle, version: &str) {
    if let Ok(marker) = server_version_marker(app) {
        let _ = fs::write(marker, version);
    }
}

/// True if semver `a` is strictly newer than `b`. Non-semver inputs → false
/// (conservative: never treat an unparseable version as an upgrade).
fn version_gt(a: &str, b: &str) -> bool {
    use semver::Version;
    match (
        Version::parse(a.trim().trim_start_matches('v')),
        Version::parse(b.trim().trim_start_matches('v')),
    ) {
        (Ok(va), Ok(vb)) => va > vb,
        _ => false,
    }
}

/// Ensure the per-user `server.mjs` exists. Installs the bundled copy on first
/// run, and on app updates only when the bundled version is NEWER than what is
/// already applied — so an app update never downgrades a server that was
/// self-updated from the signed feed.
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
    let applied = applied_server_version(&app);
    let need_copy = !dest.exists()
        || match &applied {
            Some(v) => version_gt(BUNDLED_SERVER_VERSION, v),
            None => true,
        };

    if need_copy {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&src, &dest).map_err(|e| {
            format!(
                "Could not update the bundled server ({}). If it is running in Claude, fully quit Claude and reopen this app.",
                e
            )
        })?;
        set_applied_server_version(&app, BUNDLED_SERVER_VERSION);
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
    // Make sure the server file is in place before pointing any config at it.
    let server_path = mcp_sync_server(app.clone())?;
    let targets = claude_targets();

    // Register into each product that appears installed. The bundled skill goes
    // to Claude Code, so pair the server there too — not only Claude Desktop.
    let mut written: Vec<String> = Vec::new();
    for (label, path) in &targets {
        if !target_present(label, path) {
            continue;
        }
        let mut root = read_config(path)?;
        upsert_mcp_entry(&mut root, MCP_SERVER_KEY, server_entry(&server_path));
        write_config(path, &root)?;
        written.push(format!("{} ({})", label, path.display()));
    }

    // Nothing detected as installed → default to Claude Code so the server is at
    // least where this app's skill lives.
    if written.is_empty() {
        let code = claude_code_config_path()
            .ok_or_else(|| "Could not resolve a Claude config location.".to_string())?;
        let mut root = read_config(&code)?;
        upsert_mcp_entry(&mut root, MCP_SERVER_KEY, server_entry(&server_path));
        write_config(&code, &root)?;
        written.push(format!("Claude Code ({})", code.display()));
    }

    Ok(written.join(", "))
}

#[tauri::command]
pub fn mcp_unregister() -> Result<bool, String> {
    // Remove from every target it might live in, present or not.
    let mut removed_any = false;
    for (_label, path) in claude_targets() {
        if !path.exists() {
            continue;
        }
        let mut root = read_config(&path)?;
        if remove_mcp_entry(&mut root, MCP_SERVER_KEY) {
            write_config(&path, &root)?;
            removed_any = true;
        }
    }
    Ok(removed_any)
}

#[tauri::command]
pub fn mcp_status(app: AppHandle) -> McpStatus {
    let dest = server_dest_path(&app).ok();
    let server_present = dest.as_ref().map(|p| p.exists()).unwrap_or(false);
    let server_path = dest
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let mut targets = Vec::new();
    let mut any_registered = false;
    for (label, path) in claude_targets() {
        let registered = read_config(&path)
            .ok()
            .and_then(|root| {
                root.get("mcpServers")
                    .and_then(|s| s.get(MCP_SERVER_KEY))
                    .cloned()
            })
            .is_some();
        if registered {
            any_registered = true;
        }
        targets.push(ClaudeTargetStatus {
            label: label.to_string(),
            present: target_present(label, &path),
            registered,
            path: path.to_string_lossy().to_string(),
        });
    }

    McpStatus {
        node: node_info(),
        server_path,
        server_present,
        server_version: applied_server_version(&app)
            .unwrap_or_else(|| BUNDLED_SERVER_VERSION.to_string()),
        registered_in_claude: any_registered,
        targets,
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
        config_path: claude_code_config_path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        snippet,
    })
}

// ─────────────────────────────────────────────────────────────────────────
// Signed server self-update (decoupled from app updates)
//
// `server.mjs` is EXECUTED by Node, so a downloaded copy runs as code. Every
// download is verified against the embedded minisign public key AND a sha256
// from the manifest BEFORE it is written into place. Any failure discards the
// download — a tampered or unsigned server is never installed.
// ─────────────────────────────────────────────────────────────────────────

fn http_get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = ureq::get(url)
        .set("Cache-Control", "no-cache")
        .call()
        .map_err(|e| format!("request failed: {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .read_to_end(&mut buf)
        .map_err(|e| format!("read failed: {e}"))?;
    Ok(buf)
}

fn http_get_string(url: &str) -> Result<String, String> {
    String::from_utf8(http_get_bytes(url)?).map_err(|e| format!("invalid utf-8: {e}"))
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// Verify `data` against a Tauri/minisign `.sig` file's contents using the
/// embedded public key. Both the pubkey and the signature file are base64 (the
/// Tauri convention) wrapping the minisign text.
fn verify_minisign(data: &[u8], sig_file_contents: &str) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use minisign_verify::{PublicKey, Signature};

    let pk_text = String::from_utf8(
        STANDARD
            .decode(UPDATER_PUBKEY_B64.trim())
            .map_err(|e| format!("pubkey base64: {e}"))?,
    )
    .map_err(|e| format!("pubkey utf-8: {e}"))?;
    let public_key =
        PublicKey::decode(pk_text.trim()).map_err(|e| format!("pubkey decode: {e}"))?;

    let sig_text = String::from_utf8(
        STANDARD
            .decode(sig_file_contents.trim())
            .map_err(|e| format!("signature base64: {e}"))?,
    )
    .map_err(|e| format!("signature utf-8: {e}"))?;
    let signature =
        Signature::decode(&sig_text).map_err(|e| format!("signature decode: {e}"))?;

    public_key
        .verify(data, &signature, true)
        .map_err(|e| format!("signature verification failed: {e}"))
}

fn fetch_manifest() -> Result<ServerManifest, String> {
    let body = http_get_string(&format!("{}/server-manifest.json", MCP_SERVER_FEED_BASE))?;
    serde_json::from_str(&body).map_err(|e| format!("bad manifest: {e}"))
}

/// Check the signed feed for a newer server. Never errors — network/feed
/// problems just return `checked: false` so the UI can show "couldn't check".
#[tauri::command]
pub fn mcp_check_server_update(app: AppHandle) -> ServerUpdateInfo {
    let current =
        applied_server_version(&app).unwrap_or_else(|| BUNDLED_SERVER_VERSION.to_string());
    match fetch_manifest() {
        Ok(m) => {
            let available = version_gt(&m.version, &current);
            ServerUpdateInfo {
                message: if available {
                    format!("Server update available: {} → {}", current, m.version)
                } else {
                    format!("Server is up to date ({})", current)
                },
                current_version: current,
                latest_version: Some(m.version),
                update_available: available,
                checked: true,
            }
        }
        Err(e) => ServerUpdateInfo {
            current_version: current,
            latest_version: None,
            update_available: false,
            checked: false,
            message: format!("Couldn't check the update feed: {e}"),
        },
    }
}

/// Download, verify (sha256 + minisign signature), and install the latest
/// server from the signed feed. Returns the new version on success.
#[tauri::command]
pub fn mcp_update_server(app: AppHandle) -> Result<String, String> {
    let manifest = fetch_manifest()?;
    let current =
        applied_server_version(&app).unwrap_or_else(|| BUNDLED_SERVER_VERSION.to_string());
    if !version_gt(&manifest.version, &current) {
        return Ok(format!("Already up to date ({current})"));
    }

    let server_bytes = http_get_bytes(&format!("{}/server.mjs", MCP_SERVER_FEED_BASE))?;
    let sig = http_get_string(&format!("{}/server.mjs.sig", MCP_SERVER_FEED_BASE))?;

    // Integrity gate: cheap hash check first, then the cryptographic signature.
    let digest = sha256_hex(&server_bytes);
    if !digest.eq_ignore_ascii_case(manifest.sha256.trim()) {
        return Err(format!(
            "sha256 mismatch — refusing to install (expected {}, got {})",
            manifest.sha256, digest
        ));
    }
    verify_minisign(&server_bytes, &sig)?;

    // Only after verification: write to a temp file, then atomically rename, so
    // a crash can never leave a half-written executable in place.
    let dest = server_dest_path(&app)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("mjs.download");
    fs::write(&tmp, &server_bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &dest).map_err(|e| {
        format!(
            "Verified, but could not replace the server ({}). If it is running in Claude, fully quit Claude and try again.",
            e
        )
    })?;
    set_applied_server_version(&app, &manifest.version);

    Ok(manifest.version)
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

    #[test]
    fn code_config_path_honors_claude_config_dir() {
        let home = Path::new("/home/u");
        // Unset -> ~/.claude.json
        assert_eq!(
            code_config_path_from(None, home),
            PathBuf::from("/home/u/.claude.json")
        );
        // Empty value is treated as unset.
        assert_eq!(
            code_config_path_from(Some(OsStr::new("")), home),
            PathBuf::from("/home/u/.claude.json")
        );
        // Set -> $CLAUDE_CONFIG_DIR/.claude.json (config dir, not home).
        assert_eq!(
            code_config_path_from(Some(OsStr::new("/custom/cfg")), home),
            PathBuf::from("/custom/cfg/.claude.json")
        );
    }

    #[test]
    fn version_gt_semver() {
        assert!(version_gt("1.0.1", "1.0.0"));
        assert!(version_gt("v1.2.0", "1.1.9"));
        assert!(!version_gt("1.0.0", "1.0.0"));
        assert!(!version_gt("1.0.0", "1.0.1"));
        assert!(!version_gt("garbage", "1.0.0")); // unparseable is never an upgrade
    }

    // Real signature produced by `tauri signer sign` over the exact bytes
    // b"mcp-update-test" with this project's updater key. Proves the verify
    // path works end-to-end against the embedded public key.
    const TEST_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSOVBVMzZGMDJsTi9CalVROFJLL2Q4M3hacXA0NE5iL05yOEI1Y2o1MDNyNFhEMGZPSFptWFR2U1RZVnA1N2lRS3pUeVVia09lQ3BBWlc0dWpZaDl2dmZWS3lCQUlEcEFRPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzgyNzIyODY0CWZpbGU6c2lndGVzdC5iaW4KWkVqZWtCZDI4WGZUVmNoY0lST1UzVmdzdkxlcWQ3cTFvVXJqNStLa0txay9NZFd4T21NcDV0ZDZtQy9nMjl5Y0YzZEZQOHJueUhMQ2RnYVZEeHRFQXc9PQo=";

    #[test]
    fn verify_minisign_accepts_valid_signature() {
        assert!(verify_minisign(b"mcp-update-test", TEST_SIG).is_ok());
    }

    #[test]
    fn verify_minisign_rejects_tampered_payload() {
        // one byte changed -> signature must fail
        assert!(verify_minisign(b"mcp-update-tesT", TEST_SIG).is_err());
    }

    #[test]
    fn verify_minisign_rejects_garbage_signature() {
        assert!(verify_minisign(b"mcp-update-test", "not-valid-base64!!").is_err());
    }

    #[test]
    fn sha256_hex_known_vector() {
        // sha256("abc")
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
