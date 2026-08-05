use std::{fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub vm: VmConfig,
    pub workspace: WorkspaceConfig,
    pub network: NetworkConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VmConfig {
    pub image: String,
    pub cpus: u16,
    pub memory: String,
    pub disk: String,
    pub shell: String,
    pub msb_bin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkspaceConfig {
    pub writeback: Writeback,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkConfig {
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Writeback {
    Ask,
    Never,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            image: "ubuntu:24.04".into(),
            cpus: 4,
            memory: "4G".into(),
            disk: "12G".into(),
            shell: "/bin/bash".into(),
            msb_bin: "msb".into(),
        }
    }
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            writeback: Writeback::Ask,
        }
    }
}

pub fn wreckroom_home() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("WRECKROOM_HOME") {
        return Ok(PathBuf::from(path));
    }
    let home = dirs::home_dir().context("could not determine the home directory")?;
    Ok(home.join(".wreckroom"))
}

pub fn config_path() -> Result<PathBuf> {
    Ok(wreckroom_home()?.join("config.toml"))
}

pub fn load() -> Result<Config> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(Config::default());
    }
    let text = fs::read_to_string(&path)
        .with_context(|| format!("read configuration at {}", path.display()))?;
    let config: Config = toml::from_str(&text)
        .with_context(|| format!("parse configuration at {}", path.display()))?;
    validate(&config)?;
    Ok(config)
}

pub fn validate(config: &Config) -> Result<()> {
    if config.vm.cpus == 0 {
        bail!("vm.cpus must be greater than zero");
    }
    for (name, value) in [
        ("vm.image", config.vm.image.as_str()),
        ("vm.memory", config.vm.memory.as_str()),
        ("vm.disk", config.vm.disk.as_str()),
        ("vm.shell", config.vm.shell.as_str()),
        ("vm.msb_bin", config.vm.msb_bin.as_str()),
    ] {
        if value.trim().is_empty() {
            bail!("{name} cannot be empty");
        }
    }
    Ok(())
}

pub fn init() -> Result<PathBuf> {
    let path = config_path()?;
    if path.exists() {
        bail!("configuration already exists at {}", path.display());
    }
    let parent = path.parent().context("configuration path has no parent")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("create configuration directory {}", parent.display()))?;
    let text = toml::to_string_pretty(&Config::default()).context("serialize default config")?;
    fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
    Ok(path)
}
