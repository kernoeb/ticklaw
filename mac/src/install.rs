//! Adds and removes our hooks in the Claude Code settings. The other hooks stay as they are.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const EVENTS: [&str; 10] = [
    "UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse", "PostToolUseFailure", "Notification", "Stop",
    "StopFailure", "Interrupt", "SessionEnd",
];
const MARK: &str = "ticklaw";

pub fn add(settings: &mut Value, program: &str) -> Result<()> {
    remove(settings)?;
    let root = settings.as_object_mut().context("the settings are not an object")?;
    let hooks = root.entry("hooks").or_insert_with(|| json!({})).as_object_mut().context("hooks is not an object")?;
    for event in EVENTS {
        let command = format!("[ -x '{program}' ] && '{program}' hook || true");
        let entry = json!({ "hooks": [{ "type": "command", "command": command, "timeout": 5 }] });
        hooks.entry(event).or_insert_with(|| json!([])).as_array_mut().context("a hook event is not a list")?.push(entry);
    }
    Ok(())
}

pub fn remove(settings: &mut Value) -> Result<()> {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return Ok(()) };
    for event in EVENTS {
        let Some(groups) = hooks.get_mut(event).and_then(Value::as_array_mut) else { continue };
        groups.retain(|group| !is_ours(group));
        if groups.is_empty() {
            hooks.shift_remove(event);
        }
    }
    Ok(())
}

fn is_ours(group: &Value) -> bool {
    group["hooks"].as_array().is_some_and(|list| {
        list.len() == 1 && list[0]["command"].as_str().is_some_and(|c| c.contains(MARK) && c.contains(" hook "))
    })
}

/// Changes the settings file and keeps a copy of the old one next to it.
pub fn edit(path: &Path, change: impl FnOnce(&mut Value) -> Result<()>) -> Result<()> {
    let before = if path.exists() { std::fs::read_to_string(path)? } else { "{}".to_string() };
    let mut settings: Value = serde_json::from_str(&before).context("the Claude Code settings are not valid JSON")?;
    change(&mut settings)?;
    if path.exists() {
        std::fs::copy(path, path.with_extension("json.ticklaw-backup"))?;
    }
    replace(path, &(serde_json::to_string_pretty(&settings)? + "\n"))
}

/// Writes a new file and swaps it in, so Claude Code never reads half a file. Keeps the file mode and a link.
fn replace(path: &Path, text: &str) -> Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mode = std::fs::metadata(&target).map_or(0o600, |m| m.permissions().mode());
    let new = target.with_extension("json.ticklaw-new");
    let _ = std::fs::remove_file(&new);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    file.sync_all()?;
    std::fs::rename(&new, &target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_adds_and_removes_only_our_hooks() {
        let start = json!({ "model": "x", "hooks": { "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": "other hook run" }] }] } });
        let mut settings = start.clone();
        add(&mut settings, "/Applications/ticklaw").unwrap();
        add(&mut settings, "/Applications/ticklaw").unwrap();
        assert_eq!(settings["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(settings["hooks"]["Notification"].as_array().unwrap().len(), 1);
        remove(&mut settings).unwrap();
        assert_eq!(settings, start);
    }

    #[test]
    fn it_keeps_the_file_mode_and_the_link() {
        let folder = std::env::temp_dir().join(format!("ticklaw-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (real, link) = (folder.join("real.json"), folder.join("settings.json"));
        std::fs::write(&real, r#"{"model":"x"}"#).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        edit(&link, |s| add(s, "/x/ticklaw")).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);
        edit(&link, remove).unwrap();
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
        assert_eq!(after["model"], "x");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn it_works_without_any_hooks() {
        let mut settings = json!({});
        add(&mut settings, "/x/ticklaw").unwrap();
        assert_eq!(settings["hooks"].as_object().unwrap().len(), EVENTS.len());
    }
}
