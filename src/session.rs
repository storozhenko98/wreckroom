use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{config::wreckroom_home, manifest::Manifest, msb::Msb};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub schema_version: u32,
    pub id: String,
    pub sandbox_name: String,
    pub volume_name: String,
    pub source: PathBuf,
    pub guest_lower: String,
    pub guest_source: String,
    pub guest_workdir: String,
    pub inherit: bool,
    pub network: bool,
    pub image: String,
    pub command: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub status: SessionStatus,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Creating,
    Running,
    Ready,
    Applied,
    Failed,
}

impl Session {
    pub fn new(
        source: PathBuf,
        inherit: bool,
        network: bool,
        image: String,
        command: &[OsString],
    ) -> Result<Self> {
        let source_text = source
            .to_str()
            .context("workspace path is not valid UTF-8")?;
        if source_text.contains(':') {
            bail!("workspace paths containing `:` are not supported by the current mount backend");
        }
        let current_name = safe_component(
            source
                .file_name()
                .context("cannot virtualize the filesystem root")?,
        )?;
        let suffix = &Uuid::new_v4().simple().to_string()[..8];
        let id = format!("{}-{suffix}", Utc::now().format("%Y%m%d-%H%M%S"));
        let sandbox_name = format!("wreckroom-{id}");
        let volume_name = format!("wreckroom-{id}-workspace");

        let (guest_lower, guest_source, guest_workdir) = if inherit {
            let parent = source
                .parent()
                .context("cannot inherit the parent of the filesystem root")?;
            let parent_name = safe_component(
                parent
                    .file_name()
                    .context("cannot inherit the filesystem root")?,
            )?;
            let guest_parent = format!("/work/{parent_name}");
            let guest_source = format!("{guest_parent}/{current_name}");
            (guest_parent, guest_source.clone(), guest_source)
        } else {
            (
                "/wreckroom/lower".to_string(),
                "/wreckroom/lower".to_string(),
                format!("/work/{current_name}"),
            )
        };

        let command = command
            .iter()
            .map(|part| {
                part.to_str()
                    .map(ToOwned::to_owned)
                    .context("command contains non-UTF-8 text")
            })
            .collect::<Result<Vec<_>>>()?;

        Ok(Self {
            schema_version: 1,
            id,
            sandbox_name,
            volume_name,
            source,
            guest_lower,
            guest_source,
            guest_workdir,
            inherit,
            network,
            image,
            command,
            created_at: Utc::now(),
            status: SessionStatus::Creating,
            exit_code: None,
        })
    }

    pub fn directory(&self) -> Result<PathBuf> {
        Ok(sessions_root()?.join(&self.id))
    }

    pub fn baseline_path(&self) -> Result<PathBuf> {
        Ok(self.directory()?.join("baseline.json"))
    }

    pub fn result_path(&self) -> Result<PathBuf> {
        Ok(self.directory()?.join("result"))
    }

    pub fn save(&self) -> Result<()> {
        let directory = self.directory()?;
        fs::create_dir_all(&directory)
            .with_context(|| format!("create session directory {}", directory.display()))?;
        let path = directory.join("session.json");
        let temporary = directory.join("session.json.tmp");
        let json = serde_json::to_vec_pretty(self).context("serialize session")?;
        fs::write(&temporary, json)
            .with_context(|| format!("write temporary session file {}", temporary.display()))?;
        fs::rename(&temporary, &path)
            .with_context(|| format!("install session file {}", path.display()))?;
        Ok(())
    }

    pub fn save_baseline(&self, manifest: &Manifest) -> Result<()> {
        let path = self.baseline_path()?;
        let json = serde_json::to_vec(manifest).context("serialize baseline manifest")?;
        fs::write(&path, json).with_context(|| format!("write {}", path.display()))
    }

    pub fn load_baseline(&self) -> Result<Manifest> {
        let path = self.baseline_path()?;
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
    }

    pub fn export_result(&self, msb: &Msb) -> Result<PathBuf> {
        let directory = self.directory()?;
        fs::create_dir_all(&directory)
            .with_context(|| format!("create {}", directory.display()))?;
        let staging_root = directory.join(format!("export-{}", Uuid::new_v4().simple()));
        fs::create_dir(&staging_root)
            .with_context(|| format!("create {}", staging_root.display()))?;
        let staged_result = staging_root.join("result");
        if let Err(error) = msb.copy_workspace_out(self, &staged_result) {
            let _ = fs::remove_dir_all(&staging_root);
            return Err(error);
        }

        let result = self.result_path()?;
        let previous = directory.join("result.previous");
        if previous.exists() {
            fs::remove_dir_all(&previous)
                .with_context(|| format!("remove stale {}", previous.display()))?;
        }
        if result.exists() {
            fs::rename(&result, &previous)
                .with_context(|| format!("rotate {}", result.display()))?;
        }
        if let Err(error) = fs::rename(&staged_result, &result) {
            if previous.exists() {
                let _ = fs::rename(&previous, &result);
            }
            let _ = fs::remove_dir_all(&staging_root);
            return Err(error).with_context(|| format!("install export at {}", result.display()));
        }
        fs::remove_dir_all(&staging_root)
            .with_context(|| format!("remove {}", staging_root.display()))?;
        if previous.exists() {
            fs::remove_dir_all(&previous)
                .with_context(|| format!("remove {}", previous.display()))?;
        }
        Ok(result)
    }

    pub fn load(id: &str) -> Result<Self> {
        let matches: Vec<_> = list()?
            .into_iter()
            .filter(|session| session.id == id || session.id.starts_with(id))
            .collect();
        match matches.as_slice() {
            [] => bail!("no wreckroom session matches `{id}`"),
            [session] => Ok(session.clone()),
            _ => bail!("session prefix `{id}` is ambiguous"),
        }
    }

    pub fn remove_local_state(&self) -> Result<()> {
        let directory = self.directory()?;
        if directory.exists() {
            fs::remove_dir_all(&directory)
                .with_context(|| format!("remove session state {}", directory.display()))?;
        }
        Ok(())
    }
}

pub fn sessions_root() -> Result<PathBuf> {
    Ok(wreckroom_home()?.join("sessions"))
}

pub fn list() -> Result<Vec<Session>> {
    let root = sessions_root()?;
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut sessions = Vec::new();
    for entry in fs::read_dir(&root).with_context(|| format!("read {}", root.display()))? {
        let entry = entry?;
        let path = entry.path().join("session.json");
        if !path.is_file() {
            continue;
        }
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let session: Session =
            serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
        sessions.push(session);
    }
    sessions.sort_by_key(|session| std::cmp::Reverse(session.created_at));
    Ok(sessions)
}

pub fn resolve(id: Option<&str>, current_directory: &Path) -> Result<Session> {
    if let Some(id) = id {
        return Session::load(id);
    }
    let current = current_directory
        .canonicalize()
        .unwrap_or_else(|_| current_directory.into());
    list()?
        .into_iter()
        .find(|session| session.source == current)
        .context("no session specified and no session exists for the current directory")
}

fn safe_component(component: &std::ffi::OsStr) -> Result<String> {
    let component = component
        .to_str()
        .context("workspace path is not valid UTF-8")?;
    if component.is_empty()
        || component == "."
        || component == ".."
        || component.contains(':')
        || component.contains(',')
        || component.chars().any(char::is_control)
    {
        bail!("workspace path component `{component}` is not supported");
    }
    Ok(component.to_owned())
}
