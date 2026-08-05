use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufReader, Read},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use similar::TextDiff;
use walkdir::WalkDir;

const MAX_TEXT_DIFF_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub kind: EntryKind,
    pub mode: u32,
    pub size: u64,
    pub sha256: Option<String>,
    pub link_target: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    TypeChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
}

impl Manifest {
    pub fn scan(root: &Path) -> Result<Self> {
        let mut entries = BTreeMap::new();
        for item in WalkDir::new(root).follow_links(false).sort_by_file_name() {
            let item = item.with_context(|| format!("walk {}", root.display()))?;
            let path = item.path();
            if path == root {
                continue;
            }
            let relative = path.strip_prefix(root).with_context(|| {
                format!("make {} relative to {}", path.display(), root.display())
            })?;
            let key = portable_relative_path(relative)?;
            let metadata =
                fs::symlink_metadata(path).with_context(|| format!("stat {}", path.display()))?;
            let file_type = metadata.file_type();
            let mode = metadata.permissions().mode() & 0o7777;
            let entry = if file_type.is_file() {
                Entry {
                    kind: EntryKind::File,
                    mode,
                    size: metadata.size(),
                    sha256: Some(hash_file(path)?),
                    link_target: None,
                }
            } else if file_type.is_dir() {
                Entry {
                    kind: EntryKind::Directory,
                    mode,
                    size: 0,
                    sha256: None,
                    link_target: None,
                }
            } else if file_type.is_symlink() {
                Entry {
                    kind: EntryKind::Symlink,
                    mode: 0,
                    size: 0,
                    sha256: None,
                    link_target: Some(
                        fs::read_link(path)
                            .with_context(|| format!("read symlink {}", path.display()))?,
                    ),
                }
            } else {
                bail!(
                    "unsupported special file in workspace: {} (only files, directories, and symlinks are supported)",
                    path.display()
                );
            };
            entries.insert(key, entry);
        }
        Ok(Self { entries })
    }

    pub fn changes_from(&self, baseline: &Manifest) -> Vec<Change> {
        let paths: BTreeSet<_> = self
            .entries
            .keys()
            .chain(baseline.entries.keys())
            .cloned()
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let kind = match (baseline.entries.get(&path), self.entries.get(&path)) {
                    (None, Some(_)) => ChangeKind::Added,
                    (Some(_), None) => ChangeKind::Deleted,
                    (Some(before), Some(after)) if before.kind != after.kind => {
                        ChangeKind::TypeChanged
                    }
                    (Some(before), Some(after)) if before != after => ChangeKind::Modified,
                    _ => return None,
                };
                Some(Change { path, kind })
            })
            .collect()
    }
}

pub fn print_changes(
    baseline: &Manifest,
    result: &Manifest,
    host_root: &Path,
    result_root: &Path,
    include_diff: bool,
) -> Result<()> {
    let changes = result.changes_from(baseline);
    if changes.is_empty() {
        println!("No workspace changes.");
        return Ok(());
    }

    for change in &changes {
        let marker = match change.kind {
            ChangeKind::Added => "A",
            ChangeKind::Modified => "M",
            ChangeKind::Deleted => "D",
            ChangeKind::TypeChanged => "T",
        };
        println!("{marker}  {}", change.path);
    }
    println!("\n{} changed path(s).", changes.len());

    if include_diff {
        for change in &changes {
            print_text_diff(change, baseline, result, host_root, result_root)?;
        }
    }
    Ok(())
}

fn print_text_diff(
    change: &Change,
    baseline: &Manifest,
    result: &Manifest,
    host_root: &Path,
    result_root: &Path,
) -> Result<()> {
    let before_entry = baseline.entries.get(&change.path);
    let after_entry = result.entries.get(&change.path);
    if before_entry.is_some_and(|entry| entry.kind != EntryKind::File)
        || after_entry.is_some_and(|entry| entry.kind != EntryKind::File)
    {
        return Ok(());
    }

    let before_path = host_root.join(&change.path);
    let after_path = result_root.join(&change.path);
    let before = if before_entry.is_some() {
        read_small_text(&before_path)?
    } else {
        Some(String::new())
    };
    let after = if after_entry.is_some() {
        read_small_text(&after_path)?
    } else {
        Some(String::new())
    };
    let (Some(before), Some(after)) = (before, after) else {
        println!("\nBinary or large file: {}", change.path);
        return Ok(());
    };
    if before == after {
        return Ok(());
    }
    let diff = TextDiff::from_lines(&before, &after);
    println!(
        "\n{}",
        diff.unified_diff().context_radius(3).header(
            &format!("host/{}", change.path),
            &format!("session/{}", change.path)
        )
    );
    Ok(())
}

fn read_small_text(path: &Path) -> Result<Option<String>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Some(String::new()));
        }
        Err(error) => return Err(error).with_context(|| format!("stat {}", path.display())),
    };
    if !metadata.is_file() || metadata.len() > MAX_TEXT_DIFF_BYTES {
        return Ok(None);
    }
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(String::from_utf8(bytes).ok())
}

fn hash_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 128 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .with_context(|| format!("read {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn portable_relative_path(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(part) => parts.push(part.to_str().with_context(|| {
                format!("workspace path is not valid UTF-8: {}", path.display())
            })?),
            _ => bail!("workspace path is not safely relative: {}", path.display()),
        }
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn detects_file_directory_and_symlink_changes() -> Result<()> {
        let dir = tempdir()?;
        fs::write(dir.path().join("same"), "same")?;
        fs::write(dir.path().join("changed"), "old")?;
        fs::create_dir(dir.path().join("folder"))?;
        symlink("same", dir.path().join("link"))?;
        let baseline = Manifest::scan(dir.path())?;

        fs::write(dir.path().join("changed"), "new")?;
        fs::write(dir.path().join("added"), "new")?;
        fs::remove_file(dir.path().join("same"))?;
        fs::remove_file(dir.path().join("link"))?;
        symlink("changed", dir.path().join("link"))?;
        let result = Manifest::scan(dir.path())?;
        let changes = result.changes_from(&baseline);

        assert!(
            changes
                .iter()
                .any(|c| c.path == "added" && c.kind == ChangeKind::Added)
        );
        assert!(
            changes
                .iter()
                .any(|c| c.path == "changed" && c.kind == ChangeKind::Modified)
        );
        assert!(
            changes
                .iter()
                .any(|c| c.path == "same" && c.kind == ChangeKind::Deleted)
        );
        assert!(
            changes
                .iter()
                .any(|c| c.path == "link" && c.kind == ChangeKind::Modified)
        );
        Ok(())
    }
}
