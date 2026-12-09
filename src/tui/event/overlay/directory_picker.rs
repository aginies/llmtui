//! Recursive file scanning and directory browsing shared by the pickers.
//!
//! The chat-template picker and the MMProj picker both need "walk a tree and
//! list the files matching some rule", so the walk lives here once, with the
//! bounds that keep it responsive on a large tree.
//!
//! [`browse_dir`] backs the interactive [`DirectoryPickerHandler`], which lists
//! one directory at a time so the user can walk the filesystem themselves.

use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::config_base_dir;
use crate::tui::app::{App, DirEntry, GlobalMode};

use super::OverlayHandler;

/// Maximum recursion depth for [`scan_files_recursive`].
pub const SCAN_MAX_DEPTH: usize = 4;

/// Maximum number of files [`scan_files_recursive`] returns.
pub const SCAN_MAX_RESULTS: usize = 200;

/// A file found by [`scan_files_recursive`].
#[derive(Debug, Clone)]
pub struct ScannedFile {
    /// Label relative to the scan root with `/` separators, or the bare file
    /// name when the file is not under the root.
    pub display: String,
    /// Path as found on disk.
    pub path: PathBuf,
    /// Size in bytes; 0 when it could not be read.
    pub size: u64,
}

/// Recursively collect the files under `base` for which `keep` returns true.
///
/// Bounded by [`SCAN_MAX_DEPTH`] and [`SCAN_MAX_RESULTS`], deduplicated by
/// path, and sorted case-insensitively by [`ScannedFile::display`].
pub fn scan_files_recursive(base: &Path, keep: &dyn Fn(&Path) -> bool) -> Vec<ScannedFile> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    collect(base, base, 0, keep, &mut seen, &mut files);
    files.sort_by_key(|f| f.display.to_lowercase());
    files
}

fn collect(
    base: &Path,
    dir: &Path,
    depth: usize,
    keep: &dyn Fn(&Path) -> bool,
    seen: &mut HashSet<PathBuf>,
    files: &mut Vec<ScannedFile>,
) {
    if depth > SCAN_MAX_DEPTH || files.len() >= SCAN_MAX_RESULTS {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.filter_map(|e| e.ok()) {
        if files.len() >= SCAN_MAX_RESULTS {
            return;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect(base, &path, depth + 1, keep, seen, files);
        } else if file_type.is_file() && keep(&path) && seen.insert(path.clone()) {
            let display = path.strip_prefix(base).unwrap_or(&path);
            files.push(ScannedFile {
                display: display
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
                size: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
                path,
            });
        }
    }
}

/// Default directory for user-supplied chat templates.
pub fn default_chat_templates_dir() -> String {
    config_base_dir()
        .join("llm-manager")
        .join("chat_templates")
        .to_string_lossy()
        .to_string()
}

/// Recursively list the `.jinja` files under `dir_path` as `(label, path)`.
pub fn load_jinja_files_recursive(dir_path: &str) -> Vec<(String, String)> {
    scan_files_recursive(Path::new(dir_path), &is_jinja_file)
        .into_iter()
        .map(|f| (f.display, f.path.to_string_lossy().to_string()))
        .collect()
}

fn is_jinja_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jinja"))
}

/// Rows the directory browser shows for `dir`.
///
/// Order: the parent (`".."`) when there is one, then a "select this directory"
/// row for the add-a-directory mode, then subdirectories, then — only when
/// `show_files` — the GGUF files directly inside `dir`.
///
/// Bounded by [`SCAN_MAX_RESULTS`] so a huge directory stays responsive.
pub fn browse_dir(dir: &Path, show_files: bool) -> Vec<DirEntry> {
    let mut entries = Vec::new();

    // Go up, unless we are already at the filesystem root.
    if let Some(parent) = dir.parent() {
        entries.push(DirEntry {
            name: "..".to_string(),
            path: parent.to_path_buf(),
            is_dir: true,
            size: 0,
        });
    }

    if show_files {
        // Browsing for a file: the directory itself is not a commit target.
    } else {
        entries.push(DirEntry {
            name: crate::t!("dialog.directory_picker.select_here").to_string(),
            path: dir.to_path_buf(),
            is_dir: false,
            size: 0,
        });
    }

    let Ok(rd) = std::fs::read_dir(dir) else {
        return entries;
    };

    let mut dirs: Vec<DirEntry> = Vec::new();
    let mut files: Vec<DirEntry> = Vec::new();
    for entry in rd.filter_map(|e| e.ok()) {
        if entries.len() + dirs.len() + files.len() >= SCAN_MAX_RESULTS {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if file_type.is_dir() {
            dirs.push(DirEntry {
                name: format!("{name}/"),
                path,
                is_dir: true,
                size: 0,
            });
        } else if show_files && is_gguf_file(&path) {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            files.push(DirEntry {
                name,
                path,
                is_dir: false,
                size,
            });
        }
    }

    dirs.sort_by_key(|e| e.name.to_lowercase());
    files.sort_by_key(|e| e.name.to_lowercase());
    entries.extend(dirs);
    entries.extend(files);
    entries
}

fn is_gguf_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

/// Human-readable size for a picker row; empty for directories.
pub fn format_entry_size(size: u64) -> String {
    const UNIT: u64 = 1024;
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if size < UNIT {
        return format!("{size} B");
    }
    let mut value = size as f64;
    let mut idx = 0usize;
    while value >= UNIT as f64 && idx + 1 < UNITS.len() {
        value /= UNIT as f64;
        idx += 1;
    }
    // `idx` counts divisions, so the first one lands on KiB (UNITS[0]).
    format!("{:.1} {}", value, UNITS[idx - 1])
}

/// Interactive browser behind the `b` and `d` keys of the empty Models panel.
///
/// `confirm_action` decides what a row commit means: `true` (browsing for a
/// GGUF file) offers files and adds the chosen file's directory; `false`
/// (adding a models directory) offers a "select this directory" row.
pub struct DirectoryPickerHandler;

impl OverlayHandler for DirectoryPickerHandler {
    fn can_handle(&self, mode: &GlobalMode) -> bool {
        matches!(mode, GlobalMode::DirectoryPicker { .. })
    }

    fn handle<'a>(
        &'a self,
        app: &'a mut App,
        key: KeyEvent,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let (entries_len, selected, current_path, confirm_action) =
                if let GlobalMode::DirectoryPicker {
                    entries,
                    selected,
                    current_path,
                    confirm_action,
                    ..
                } = &app.ui.global_mode
                {
                    (
                        entries.len(),
                        *selected,
                        current_path.clone(),
                        *confirm_action,
                    )
                } else {
                    return;
                };

            // Files are offered only when browsing for one; otherwise the list
            // carries a "select this directory" row instead.
            let show_files = confirm_action;

            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    if let GlobalMode::DirectoryPicker { selected, .. } = &mut app.ui.global_mode {
                        *selected = selected.saturating_sub(1);
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if let GlobalMode::DirectoryPicker { selected, .. } = &mut app.ui.global_mode {
                        *selected = (*selected + 1).min(entries_len.saturating_sub(1));
                    }
                }
                KeyCode::PageUp => {
                    if let GlobalMode::DirectoryPicker { selected, .. } = &mut app.ui.global_mode {
                        *selected = selected.saturating_sub(5);
                    }
                }
                KeyCode::PageDown => {
                    if let GlobalMode::DirectoryPicker { selected, .. } = &mut app.ui.global_mode {
                        *selected = (*selected + 5).min(entries_len.saturating_sub(1));
                    }
                }
                KeyCode::Backspace => {
                    if let Some(parent) = current_path.parent() {
                        open_dir(app, parent.to_path_buf(), show_files);
                    }
                }
                KeyCode::Enter if selected < entries_len => {
                    let entry =
                        if let GlobalMode::DirectoryPicker { entries, .. } = &app.ui.global_mode {
                            entries[selected].clone()
                        } else {
                            return;
                        };
                    // Directories are navigated into; their path is already the
                    // destination, so `..` needs no extra parent step.
                    if entry.is_dir {
                        open_dir(app, entry.path, show_files);
                    } else {
                        commit(app, &entry.path, confirm_action).await;
                        app.ui.global_mode = GlobalMode::Normal;
                    }
                }
                KeyCode::Esc => {
                    app.ui.global_mode = GlobalMode::Normal;
                }
                KeyCode::Char('h') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    app.ui.global_mode = GlobalMode::Normal;
                }
                _ => {}
            }
        })
    }
}

/// Re-open the browser at `path`, resetting the selection and scroll.
fn open_dir(app: &mut App, path: PathBuf, show_files: bool) {
    let entries = browse_dir(&path, show_files);
    if let GlobalMode::DirectoryPicker {
        entries: slot,
        selected,
        scroll_offset,
        current_path,
        ..
    } = &mut app.ui.global_mode
    {
        *slot = entries;
        *selected = 0;
        *scroll_offset = 0;
        *current_path = path;
    }
}

/// Register `path` as a models directory and rescan.
async fn commit(app: &mut App, path: &Path, confirm_action: bool) {
    // Browsing for a file registers the directory that holds it.
    let dir = if confirm_action {
        path.parent().unwrap_or(path)
    } else {
        path
    };

    if app.config.models_dirs.iter().any(|d| d == dir) {
        app.add_log(
            crate::t_fmt!("log.directory_already_tracked", dir.to_string_lossy()),
            crate::config::LogLevel::Info,
        );
        return;
    }

    app.config.models_dirs.push(dir.to_path_buf());
    if let Err(e) = app.config.save() {
        app.add_log(
            crate::t_fmt!("log.directory_config_save_failed", e.to_string()),
            crate::config::LogLevel::Error,
        );
        return;
    }
    app.reload_models();
    app.add_log(
        crate::t_fmt!(
            "log.directory_added",
            dir.to_string_lossy(),
            app.models.len()
        ),
        crate::config::LogLevel::Info,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway tree: two subdirectories, two GGUF files (different cases)
    /// and one file that must never be listed.
    fn temp_tree(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "llm-manager-dirpicker-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub2")).unwrap();
        std::fs::create_dir_all(dir.join("sub1")).unwrap();
        std::fs::write(dir.join("a.gguf"), b"x").unwrap();
        std::fs::write(dir.join("B.GGUF"), b"yy").unwrap();
        std::fs::write(dir.join("notes.txt"), b"z").unwrap();
        dir
    }

    #[test]
    fn browse_dir_orders_parent_then_dirs_then_gguf_files() {
        let dir = temp_tree("order");
        let entries = browse_dir(&dir, true);
        let _ = std::fs::remove_dir_all(&dir);

        // The parent row comes first and is navigable.
        assert_eq!(entries[0].name, "..");
        assert!(entries[0].is_dir);

        // Both subdirectories follow, before any file.
        assert!(entries[1..3].iter().all(|e| e.is_dir));
        assert_eq!(entries[1].name, "sub1/");
        assert_eq!(entries[2].name, "sub2/");

        // Then only the GGUF files, case-insensitively sorted.
        let files: Vec<&str> = entries[3..].iter().map(|e| e.name.as_str()).collect();
        assert_eq!(files, vec!["a.gguf", "B.GGUF"]);
        assert!(entries[3..].iter().all(|e| !e.is_dir));
        assert!(
            entries
                .iter()
                .filter(|e| !e.is_dir)
                .all(|e| e.name.to_lowercase().ends_with(".gguf"))
        );
    }

    #[test]
    fn browse_dir_add_mode_offers_current_dir_and_hides_files() {
        let dir = temp_tree("add");
        let entries = browse_dir(&dir, false);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(entries[0].name, "..");

        // Row 1 commits the directory we are looking at.
        assert!(!entries[1].is_dir);
        assert_eq!(entries[1].path, dir);
        assert_ne!(entries[1].name, "..");

        // Subdirectories follow, and no files are listed.
        assert_eq!(entries[2].name, "sub1/");
        assert_eq!(entries[3].name, "sub2/");
        assert!(!entries.iter().any(|e| !e.is_dir && e.path != dir));
    }

    #[test]
    fn browse_dir_at_filesystem_root_omits_parent_row() {
        let entries = browse_dir(Path::new("/"), true);
        assert!(!entries.iter().any(|e| e.name == ".."));
    }

    #[test]
    fn browse_dir_on_unreadable_dir_yields_nothing_navigable() {
        let dir = std::env::temp_dir().join("llm-manager-dirpicker-absent");
        let _ = std::fs::remove_dir_all(&dir);
        let entries = browse_dir(&dir, true);
        assert!(entries.iter().all(|e| e.name == ".."));
    }

    #[test]
    fn format_entry_size_uses_binary_units() {
        assert_eq!(format_entry_size(0), "0 B");
        assert_eq!(format_entry_size(1023), "1023 B");
        // The off-by-one that mattered: 1024 bytes is KiB, not MiB.
        assert_eq!(format_entry_size(1024), "1.0 KiB");
        assert_eq!(format_entry_size(1536), "1.5 KiB");
        assert_eq!(format_entry_size(1024 * 1024), "1.0 MiB");
        assert_eq!(format_entry_size(1024u64.pow(3)), "1.0 GiB");
        assert_eq!(format_entry_size(1024u64.pow(4)), "1024.0 GiB");
    }
}
