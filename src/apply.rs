use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io,
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use uuid::Uuid;

use crate::manifest::{Change, Entry, EntryKind, Manifest};

#[derive(Debug)]
pub struct ApplyOutcome {
    pub changed_paths: usize,
}

pub fn apply(
    source_root: &Path,
    result_root: &Path,
    baseline: &Manifest,
    force: bool,
) -> Result<ApplyOutcome> {
    let result = Manifest::scan(result_root)?;
    let current = Manifest::scan(source_root)?;
    let changes = result.changes_from(baseline);
    let conflicts = find_conflicts(&changes, baseline, &current, &result);
    if !conflicts.is_empty() && !force {
        let paths = conflicts.into_iter().collect::<Vec<_>>().join("\n  ");
        bail!(
            "host files changed after this session started; refusing to overwrite:\n  {paths}\nrerun with --force only after reviewing both versions"
        );
    }

    let mut removals: Vec<_> = changes
        .iter()
        .filter(|change| {
            let current_kind = current.entries.get(&change.path).map(|entry| entry.kind);
            let result_kind = result.entries.get(&change.path).map(|entry| entry.kind);
            result_kind.is_none() || (current_kind.is_some() && current_kind != result_kind)
        })
        .collect();
    removals.sort_by_key(|change| std::cmp::Reverse(path_depth(&change.path)));
    for change in removals {
        remove_path(source_root, &change.path)?;
    }

    let mut directories: Vec<_> = changes
        .iter()
        .filter(|change| {
            result
                .entries
                .get(&change.path)
                .is_some_and(|entry| entry.kind == EntryKind::Directory)
        })
        .collect();
    directories.sort_by_key(|change| path_depth(&change.path));
    for change in &directories {
        create_directory(source_root, &change.path)?;
    }

    let mut materialized: Vec<_> = changes
        .iter()
        .filter(|change| {
            result
                .entries
                .get(&change.path)
                .is_some_and(|entry| entry.kind != EntryKind::Directory)
        })
        .collect();
    materialized.sort_by_key(|change| path_depth(&change.path));
    for change in materialized {
        let entry = result
            .entries
            .get(&change.path)
            .context("result entry disappeared while applying")?;
        materialize_entry(source_root, result_root, &change.path, entry)?;
    }

    directories.sort_by_key(|change| std::cmp::Reverse(path_depth(&change.path)));
    for change in directories {
        let entry = result
            .entries
            .get(&change.path)
            .context("result directory disappeared while applying")?;
        let target = checked_target(source_root, &change.path)?;
        fs::set_permissions(&target, fs::Permissions::from_mode(entry.mode))
            .with_context(|| format!("set permissions on {}", target.display()))?;
    }

    Ok(ApplyOutcome {
        changed_paths: changes.len(),
    })
}

fn find_conflicts(
    changes: &[Change],
    baseline: &Manifest,
    current: &Manifest,
    result: &Manifest,
) -> BTreeSet<String> {
    let mut conflicts = BTreeSet::new();
    for change in changes {
        let before = baseline.entries.get(&change.path);
        let now = current.entries.get(&change.path);
        let after = result.entries.get(&change.path);
        if now != before && now != after {
            conflicts.insert(change.path.clone());
            continue;
        }

        let removed_directory = before.is_some_and(|entry| entry.kind == EntryKind::Directory)
            && after.is_none_or(|entry| entry.kind != EntryKind::Directory);
        if removed_directory && subtree_changed(&change.path, baseline, current) {
            conflicts.insert(change.path.clone());
        }
    }
    conflicts
}

fn subtree_changed(prefix: &str, baseline: &Manifest, current: &Manifest) -> bool {
    let nested_prefix = format!("{prefix}/");
    let keys: BTreeSet<_> = baseline
        .entries
        .keys()
        .chain(current.entries.keys())
        .filter(|path| path.as_str() == prefix || path.starts_with(&nested_prefix))
        .collect();
    keys.into_iter()
        .any(|path| baseline.entries.get(path) != current.entries.get(path))
}

fn remove_path(root: &Path, relative: &str) -> Result<()> {
    let target = checked_target(root, relative)?;
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() || metadata.is_file() => {
            fs::remove_file(&target).with_context(|| format!("remove {}", target.display()))?;
        }
        Ok(metadata) if metadata.is_dir() => {
            fs::remove_dir_all(&target)
                .with_context(|| format!("remove directory {}", target.display()))?;
        }
        Ok(_) => bail!("refusing to remove special file {}", target.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("stat {}", target.display())),
    }
    Ok(())
}

fn create_directory(root: &Path, relative: &str) -> Result<()> {
    let target = checked_target(root, relative)?;
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => bail!(
            "cannot create directory over existing path {}",
            target.display()
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir(&target)
            .with_context(|| format!("create directory {}", target.display())),
        Err(error) => Err(error).with_context(|| format!("stat {}", target.display())),
    }
}

fn materialize_entry(root: &Path, result_root: &Path, relative: &str, entry: &Entry) -> Result<()> {
    let target = checked_target(root, relative)?;
    let source = result_root.join(relative);
    match entry.kind {
        EntryKind::File => install_file(&source, &target, entry.mode),
        EntryKind::Symlink => {
            let link_target = entry
                .link_target
                .as_ref()
                .context("symlink entry has no target")?;
            validate_symlink_target(Path::new(relative), link_target)?;
            install_symlink(&target, link_target)
        }
        EntryKind::Directory => unreachable!("directories are installed separately"),
    }
}

fn install_file(source: &Path, target: &Path, mode: u32) -> Result<()> {
    let parent = target.parent().context("target file has no parent")?;
    let temporary = parent.join(format!(".wreckroom-{}.tmp", Uuid::new_v4().simple()));
    let mut input = fs::File::open(source)
        .with_context(|| format!("open session file {}", source.display()))?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .with_context(|| format!("create temporary file {}", temporary.display()))?;
    let result = (|| -> Result<()> {
        io::copy(&mut input, &mut output).with_context(|| format!("copy {}", source.display()))?;
        output
            .set_permissions(fs::Permissions::from_mode(mode))
            .with_context(|| format!("set permissions on {}", temporary.display()))?;
        output
            .sync_all()
            .with_context(|| format!("sync {}", temporary.display()))?;
        fs::rename(&temporary, target).with_context(|| format!("install {}", target.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn install_symlink(target: &Path, link_target: &Path) -> Result<()> {
    let parent = target.parent().context("target symlink has no parent")?;
    let temporary = parent.join(format!(".wreckroom-{}.tmp", Uuid::new_v4().simple()));
    symlink(link_target, &temporary)
        .with_context(|| format!("create temporary symlink {}", temporary.display()))?;
    if let Err(error) = fs::rename(&temporary, target) {
        let _ = fs::remove_file(&temporary);
        return Err(error).with_context(|| format!("install symlink {}", target.display()));
    }
    Ok(())
}

fn checked_target(root: &Path, relative: &str) -> Result<PathBuf> {
    let relative = Path::new(relative);
    let mut current = root.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    if components.is_empty() {
        bail!("empty workspace-relative path");
    }
    for (index, component) in components.iter().enumerate() {
        let Component::Normal(part) = component else {
            bail!("unsafe workspace-relative path: {}", relative.display());
        };
        current.push(part);
        if index + 1 < components.len() {
            match fs::symlink_metadata(&current) {
                Ok(metadata) if metadata.file_type().is_symlink() => bail!(
                    "refusing to apply through host symlink parent {}",
                    current.display()
                ),
                Ok(metadata) if !metadata.is_dir() => {
                    bail!("host parent is not a directory: {}", current.display())
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => bail!(
                    "host parent does not exist while applying: {}",
                    current.display()
                ),
                Err(error) => {
                    return Err(error).with_context(|| format!("stat {}", current.display()));
                }
            }
        }
    }
    Ok(current)
}

fn validate_symlink_target(path: &Path, target: &Path) -> Result<()> {
    if target.is_absolute() {
        bail!(
            "refusing to apply absolute symlink {} -> {}",
            path.display(),
            target.display()
        );
    }
    let mut depth = path
        .parent()
        .map_or(0, |parent| parent.components().count());
    for component in target.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            Component::ParentDir => bail!(
                "refusing to apply symlink that escapes the workspace: {} -> {}",
                path.display(),
                target.display()
            ),
            _ => bail!("unsafe symlink target: {}", target.display()),
        }
    }
    Ok(())
}

fn path_depth(path: &str) -> usize {
    path.split('/').count()
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn applies_add_modify_and_delete() -> Result<()> {
        let host = tempdir()?;
        let result = tempdir()?;
        fs::write(host.path().join("modify"), "old")?;
        fs::write(host.path().join("delete"), "bye")?;
        let baseline = Manifest::scan(host.path())?;

        fs::write(result.path().join("modify"), "new")?;
        fs::write(result.path().join("added"), "hello")?;
        let outcome = apply(host.path(), result.path(), &baseline, false)?;

        assert_eq!(outcome.changed_paths, 3);
        assert_eq!(fs::read_to_string(host.path().join("modify"))?, "new");
        assert_eq!(fs::read_to_string(host.path().join("added"))?, "hello");
        assert!(!host.path().join("delete").exists());
        Ok(())
    }

    #[test]
    fn refuses_concurrent_host_change() -> Result<()> {
        let host = tempdir()?;
        let result = tempdir()?;
        fs::write(host.path().join("file"), "baseline")?;
        let baseline = Manifest::scan(host.path())?;
        fs::write(host.path().join("file"), "host changed")?;
        fs::write(result.path().join("file"), "guest changed")?;

        let error = apply(host.path(), result.path(), &baseline, false).unwrap_err();
        assert!(error.to_string().contains("refusing to overwrite"));
        assert_eq!(
            fs::read_to_string(host.path().join("file"))?,
            "host changed"
        );
        Ok(())
    }

    #[test]
    fn refuses_to_delete_directory_with_new_host_file() -> Result<()> {
        let host = tempdir()?;
        let result = tempdir()?;
        fs::create_dir(host.path().join("folder"))?;
        fs::write(host.path().join("folder/original"), "original")?;
        let baseline = Manifest::scan(host.path())?;
        fs::write(host.path().join("folder/new-host-file"), "new")?;

        let error = apply(host.path(), result.path(), &baseline, false).unwrap_err();
        assert!(error.to_string().contains("folder"));
        assert!(host.path().join("folder/new-host-file").exists());
        Ok(())
    }

    #[test]
    fn refuses_escaping_symlink() -> Result<()> {
        let host = tempdir()?;
        let result = tempdir()?;
        let baseline = Manifest::scan(host.path())?;
        symlink("../../outside", result.path().join("bad"))?;

        let error = apply(host.path(), result.path(), &baseline, false).unwrap_err();
        assert!(error.to_string().contains("escapes the workspace"));
        Ok(())
    }

    #[test]
    fn force_can_replace_a_concurrently_changed_file_type() -> Result<()> {
        let host = tempdir()?;
        let result = tempdir()?;
        fs::write(host.path().join("path"), "baseline")?;
        let baseline = Manifest::scan(host.path())?;
        fs::remove_file(host.path().join("path"))?;
        fs::create_dir(host.path().join("path"))?;
        fs::write(result.path().join("path"), "guest")?;

        apply(host.path(), result.path(), &baseline, true)?;
        assert_eq!(fs::read_to_string(host.path().join("path"))?, "guest");
        Ok(())
    }
}
