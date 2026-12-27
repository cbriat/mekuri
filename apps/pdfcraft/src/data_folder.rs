//! Mekuri's first start takes over PdfCraft's preferences, File ▸ History, spelling dictionary and
//! crash recovery by copying its data folder. PdfCraft's folder stays as it was, so PdfCraft
//! still starts with its own settings; its logs are not copied.

use std::io;
use std::path::Path;

/// Copy `old` to `new` once: nothing happens when `new` exists already or `old` doesn't. A copy
/// that fails part-way is removed, so the next start tries again from the beginning.
pub(crate) fn copy_once(old: &Path, new: &Path) -> io::Result<bool> {
    if !old.is_dir() || new.exists() {
        return Ok(false);
    }
    let partial = new.with_extension("copying");
    let _ = std::fs::remove_dir_all(&partial);
    if let Err(e) = copy_tree(old, &partial).and_then(|()| std::fs::rename(&partial, new)) {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }
    Ok(true)
}

/// Copies files and folders; links and the `logs` folder are left out.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            if entry.file_name() != "logs" {
                copy_tree(&entry.path(), &target)?;
            }
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mekuri-data-folder-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_settings_and_history_come_over_and_the_old_folder_stays() {
        let dir = folder("copy");
        let (old, new) = (dir.join("PdfCraft"), dir.join("Mekuri"));
        std::fs::create_dir_all(old.join("Recovery")).unwrap();
        std::fs::create_dir_all(old.join("logs")).unwrap();
        std::fs::write(old.join("app.ron"), "settings").unwrap();
        std::fs::write(old.join("history.json"), "[]").unwrap();
        std::fs::write(old.join("Recovery").join("doc.pdf"), "unsaved").unwrap();
        std::fs::write(old.join("logs").join("pdfcraft.log"), "log").unwrap();

        assert!(copy_once(&old, &new).unwrap());
        for file in ["app.ron", "history.json", "Recovery/doc.pdf"] {
            assert_eq!(std::fs::read(new.join(file)).unwrap(), std::fs::read(old.join(file)).unwrap(), "{file} came over");
        }
        assert!(!new.join("logs").exists(), "the logs stay behind");
        assert!(old.join("app.ron").is_file(), "PdfCraft keeps its own folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_of_its_own_is_never_overwritten() {
        let dir = folder("once");
        let (old, new) = (dir.join("PdfCraft"), dir.join("Mekuri"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("app.ron"), "old").unwrap();
        std::fs::write(new.join("app.ron"), "mine").unwrap();
        assert!(!copy_once(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(new.join("app.ron")).unwrap(), "mine");
        assert!(!copy_once(&dir.join("missing"), &dir.join("elsewhere")).unwrap(), "nothing to copy");
        assert!(!dir.join("elsewhere").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
