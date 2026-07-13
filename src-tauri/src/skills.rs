//! Power Automate skill integration.
//!
//! The app bundles the `power-automate-flows` Claude Code skill (a folder of
//! Markdown: `SKILL.md` + `references/`) as Tauri resources. Unlike the MCP
//! server, a skill is instructions — not executed code — and Claude Code
//! auto-discovers skills under `~/.claude/skills/`. So there is no runtime
//! check, no config file to edit, and no signed self-update feed: the skill
//! updates when the app updates (re-run install).

use serde::Serialize;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// Folder name of the bundled skill and its installed copy.
const SKILL_NAME: &str = "power-automate-flows";

#[derive(Debug, Serialize)]
pub struct SkillStatus {
    pub installed: bool,
    pub install_path: String,
    pub skills_root: String,
}

// ─────────────────────────────────────────────────────────────────────────
// Paths
// ─────────────────────────────────────────────────────────────────────────

fn home_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    let key = "USERPROFILE";
    #[cfg(not(target_os = "windows"))]
    let key = "HOME";
    std::env::var(key)
        .map(PathBuf::from)
        .map_err(|_| format!("{key} not set"))
}

/// Where Claude Code discovers personal skills. Defaults to `~/.claude/skills`,
/// but `CLAUDE_CONFIG_DIR` relocates the whole config dir, so honor it here too.
fn claude_skills_root() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir).join("skills"));
        }
    }
    Ok(home_dir()?.join(".claude").join("skills"))
}

fn installed_skill_path() -> Result<PathBuf, String> {
    Ok(claude_skills_root()?.join(SKILL_NAME))
}

/// Where the bundled skill lands at runtime. Tauri preserves the relative path
/// declared in `bundle.resources`, but layouts have shifted across versions, so
/// probe the likely candidates (mirrors `mcp::bundled_server_path`).
fn bundled_skill_path(app: &AppHandle) -> Result<PathBuf, String> {
    let res = app.path().resource_dir().map_err(|e| e.to_string())?;
    let candidates = [
        res.join("resources").join("skills").join(SKILL_NAME),
        res.join("skills").join(SKILL_NAME),
    ];
    for c in candidates.iter() {
        if c.exists() {
            return Ok(c.clone());
        }
    }
    // Canonical location, for a clear error message when missing.
    Ok(res.join("resources").join("skills").join(SKILL_NAME))
}

// ─────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────

/// Recursively copy `src` into `dst` (creating `dst`).
fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Open a folder in the OS file manager (mirrors `commands::open_url`).
fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        Command::new("explorer")
            .arg(path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Zip `dir` into `zip`, with archive paths relative to `base`'s parent so the
/// archive contains a top-level `power-automate-flows/` folder.
fn zip_dir(
    base: &Path,
    dir: &Path,
    zip: &mut zip::ZipWriter<fs::File>,
    opts: zip::write::SimpleFileOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let prefix = base.parent().unwrap_or(base);
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let rel = path.strip_prefix(prefix)?.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            zip.add_directory(format!("{rel}/"), opts)?;
            zip_dir(base, &path, zip, opts)?;
        } else {
            zip.start_file(rel, opts)?;
            zip.write_all(&fs::read(&path)?)?;
        }
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────
// Commands the UI calls
// ─────────────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn skill_status() -> SkillStatus {
    let root = claude_skills_root().unwrap_or_default();
    let path = root.join(SKILL_NAME);
    SkillStatus {
        // A real install always has SKILL.md — presence of the folder alone
        // isn't enough (a half-written copy shouldn't read as installed).
        installed: path.join("SKILL.md").exists(),
        install_path: path.to_string_lossy().to_string(),
        skills_root: root.to_string_lossy().to_string(),
    }
}

/// Copy the bundled skill into `~/.claude/skills/power-automate-flows`,
/// replacing any existing copy. Idempotent — doubles as "update".
#[tauri::command]
pub fn skill_install(app: AppHandle) -> Result<String, String> {
    let src = bundled_skill_path(&app)?;
    if !src.exists() {
        return Err(format!(
            "Bundled skill not found at {}. (In `tauri dev` resources aren't staged — test with a real build.)",
            src.display()
        ));
    }
    let dest = installed_skill_path()?;
    // Remove first so files dropped in a newer bundle don't linger behind.
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
    }
    copy_dir_all(&src, &dest).map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
pub fn skill_uninstall() -> Result<bool, String> {
    let dest = installed_skill_path()?;
    if !dest.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Ensure `~/.claude/skills` exists and open it in the OS file manager.
#[tauri::command]
pub fn skill_open_folder() -> Result<String, String> {
    let root = claude_skills_root()?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    reveal_in_file_manager(&root)?;
    Ok(root.to_string_lossy().to_string())
}

/// Package the bundled skill as a single `.skill` file (a zip archive) in the
/// user's Downloads folder and reveal it. Install by extracting it into
/// `~/.claude/skills/`, or just use the one-click Install button.
#[tauri::command]
pub fn skill_export(app: AppHandle) -> Result<String, String> {
    let src = bundled_skill_path(&app)?;
    if !src.exists() {
        return Err(format!("Bundled skill not found at {}.", src.display()));
    }
    let downloads = match app.path().download_dir() {
        Ok(d) => d,
        Err(_) => home_dir()?,
    };
    fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
    let out = downloads.join(format!("{SKILL_NAME}.skill"));

    let file = fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    zip_dir(&src, &src, &mut zip, opts).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;

    let _ = reveal_in_file_manager(&downloads);
    Ok(out.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_dir_all_replicates_tree() {
        let base = std::env::temp_dir().join(format!("skilltest-{}", std::process::id()));
        let src = base.join("src");
        let dst = base.join("dst");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(src.join("references")).unwrap();
        fs::write(src.join("SKILL.md"), b"# skill").unwrap();
        fs::write(src.join("references").join("a.md"), b"a").unwrap();

        copy_dir_all(&src, &dst).unwrap();

        assert_eq!(fs::read_to_string(dst.join("SKILL.md")).unwrap(), "# skill");
        assert_eq!(
            fs::read_to_string(dst.join("references").join("a.md")).unwrap(),
            "a"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
