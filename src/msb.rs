use std::{ffi::OsString, path::Path, process::Command};

use anyhow::{Context, Result, bail};

use crate::{config::Config, session::Session};

pub struct Msb {
    binary: OsString,
}

impl Msb {
    pub fn new(config: &Config) -> Self {
        let binary =
            std::env::var_os("WRECKROOM_MSB").unwrap_or_else(|| OsString::from(&config.vm.msb_bin));
        Self { binary }
    }

    pub fn version(&self) -> Result<String> {
        let output = Command::new(&self.binary)
            .arg("--version")
            .output()
            .with_context(|| {
                format!(
                    "could not run {:?}; install Microsandbox or set WRECKROOM_MSB",
                    self.binary
                )
            })?;
        if !output.status.success() {
            bail!("Microsandbox version check failed with {}", output.status);
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    pub fn create(&self, session: &Session, config: &Config) -> Result<()> {
        let source = if session.inherit {
            session
                .source
                .parent()
                .context("cannot inherit the parent of the filesystem root")?
        } else {
            &session.source
        };
        let mount = format!(
            "{}:{}:ro,nodev,nosuid",
            source.display(),
            session.guest_lower
        );
        let volume = format!(
            "{}:/wreckroom/state:kind=disk,size={}",
            session.volume_name, config.vm.disk
        );

        let mut command = Command::new(&self.binary);
        command
            .arg("create")
            .arg("--name")
            .arg(&session.sandbox_name)
            .arg("--cpus")
            .arg(config.vm.cpus.to_string())
            .arg("--memory")
            .arg(&config.vm.memory)
            .arg("--mount-dir")
            .arg(mount)
            .arg("--mount-named")
            .arg(volume);
        if !session.network {
            command.arg("--no-net");
        }
        command.arg(&session.image);
        run_checked(&mut command, "create sandbox")
    }

    pub fn prepare_workspace(&self, session: &Session) -> Result<()> {
        const SCRIPT: &str = r#"set -eu
state=/wreckroom/state
workspace="$state/workspace"
lower="$1"
target="$2"
if [ ! -e "$state/.initialized" ]; then
  mkdir -p "$workspace"
  cp -a "$lower"/. "$workspace"/
  : > "$state/.initialized"
fi
mkdir -p "$target"
if ! mountpoint -q "$target"; then
  mount --bind "$workspace" "$target"
fi
"#;
        let mut command = Command::new(&self.binary);
        command
            .arg("exec")
            .arg("--no-tty")
            .arg(&session.sandbox_name)
            .arg("--")
            .arg("/bin/sh")
            .arg("-ec")
            .arg(SCRIPT)
            .arg("wreckroom-setup")
            .arg(&session.guest_source)
            .arg(&session.guest_workdir);
        run_checked(&mut command, "prepare private workspace")
    }

    pub fn exec(&self, session: &Session, command_args: &[OsString], shell: &str) -> Result<i32> {
        let mut command = Command::new(&self.binary);
        command
            .arg("exec")
            .arg("--workdir")
            .arg(&session.guest_workdir)
            .arg(&session.sandbox_name)
            .arg("--");
        if command_args.is_empty() {
            command.arg(shell);
        } else {
            command.args(command_args);
        }
        let status = command.status().context("run command in sandbox")?;
        Ok(status.code().unwrap_or(1))
    }

    pub fn copy_workspace_out(&self, session: &Session, destination: &Path) -> Result<()> {
        let source = format!("{}:/wreckroom/state/workspace", session.sandbox_name);
        let mut command = Command::new(&self.binary);
        command
            .arg("copy")
            .arg("--quiet")
            .arg(source)
            .arg(destination);
        run_checked(&mut command, "copy workspace out of sandbox")
    }

    pub fn remove(&self, session: &Session) -> Result<()> {
        let mut remove_sandbox = Command::new(&self.binary);
        remove_sandbox
            .arg("rm")
            .arg("--force")
            .arg(&session.sandbox_name);
        let sandbox_result = run_checked(&mut remove_sandbox, "remove sandbox");

        let mut remove_volume = Command::new(&self.binary);
        remove_volume
            .arg("volume")
            .arg("rm")
            .arg(&session.volume_name);
        let volume_result = run_checked(&mut remove_volume, "remove workspace volume");

        sandbox_result.and(volume_result)
    }
}

fn run_checked(command: &mut Command, description: &str) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("{description}: launch command"))?;
    if !status.success() {
        bail!("{description} failed with {status}");
    }
    Ok(())
}
