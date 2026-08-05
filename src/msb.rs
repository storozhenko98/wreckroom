use std::{
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use uuid::Uuid;

use crate::{config::Config, session::Session};

pub struct Msb {
    binary: OsString,
    brew_managed: bool,
}

impl Msb {
    pub fn new(config: &Config) -> Self {
        let overridden = std::env::var_os("WRECKROOM_MSB");
        let binary = overridden
            .clone()
            .unwrap_or_else(|| OsString::from(&config.vm.msb_bin));
        let brew_managed = overridden.is_none() && config.vm.msb_bin == "msb";
        Self {
            binary,
            brew_managed,
        }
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

    pub fn ensure_available(&self) -> Result<String> {
        let error = match self.version() {
            Ok(version) => return Ok(version),
            Err(error) => error,
        };
        let missing = error.chain().any(|cause| {
            cause
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
        });
        if !self.brew_managed || !missing {
            return Err(error);
        }

        let brew = find_brew().context(
            "Microsandbox is required, and Homebrew was not found. Install Homebrew from \
             https://brew.sh, then run `brew install superradcompany/tap/microsandbox`",
        )?;
        if !io::stdin().is_terminal() {
            bail!(
                "Microsandbox is required. Install it with \
                 `brew install superradcompany/tap/microsandbox`"
            );
        }

        print!("Microsandbox is required. Install it with Homebrew now? [Y/n] ");
        io::stdout().flush().context("flush dependency prompt")?;
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .context("read dependency prompt")?;
        if !matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "" | "y" | "yes"
        ) {
            bail!(
                "Microsandbox installation declined; run \
                 `brew install superradcompany/tap/microsandbox` when ready"
            );
        }

        let status = Command::new(brew)
            .args(["install", "superradcompany/tap/microsandbox"])
            .status()
            .context("launch Homebrew")?;
        if !status.success() {
            bail!("Homebrew failed to install Microsandbox with {status}");
        }
        self.version()
            .context("Microsandbox was installed, but `msb --version` still failed")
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
        let mut command = Command::new(&self.binary);
        command
            .arg("exec")
            .arg("--no-tty")
            .arg(&session.sandbox_name)
            .arg("--")
            .arg("/bin/sh")
            .arg("-ec")
            .arg(WORKSPACE_SCRIPT)
            .arg("wreckroom-setup")
            .arg(&session.guest_source)
            .arg(&session.guest_workdir);
        run_checked(&mut command, "prepare private COW workspace")
    }

    pub fn exec(&self, session: &Session, command_args: &[OsString], shell: &str) -> Result<i32> {
        let mut command = Command::new(&self.binary);
        command
            .arg("exec")
            .arg(&session.sandbox_name)
            .arg("--")
            .arg("/bin/sh")
            .arg("-ec")
            .arg(EXEC_SCRIPT)
            .arg("wreckroom-command")
            .arg(&session.guest_source)
            .arg(&session.guest_workdir)
            .arg(shell)
            .args(command_args);
        let status = command.status().context("run command in sandbox")?;
        Ok(status.code().unwrap_or(1))
    }

    pub fn copy_workspace_out(&self, session: &Session, destination: &Path) -> Result<()> {
        // Microsandbox may clean up mounts made by a completed exec request. Keep
        // the request that created the OverlayFS mount alive for the entire copy.
        let mount = WorkspaceMount::start(&self.binary, session)?;
        let source = format!("{}:{}", session.sandbox_name, session.guest_workdir);
        let mut command = Command::new(&self.binary);
        command
            .arg("copy")
            .arg("--quiet")
            .arg(source)
            .arg(destination);
        let copy_result = run_checked(&mut command, "copy merged workspace out of sandbox");
        let close_result = mount.finish();
        copy_result.and(close_result)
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

fn find_brew() -> Option<OsString> {
    [
        OsString::from("brew"),
        OsString::from("/opt/homebrew/bin/brew"),
        OsString::from("/home/linuxbrew/.linuxbrew/bin/brew"),
    ]
    .into_iter()
    .find(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

const WORKSPACE_SCRIPT: &str = r#"set -eu
state=/wreckroom/state
upper="$state/upper"
work="$state/work"
lower="$1"
target="$2"
mkdir -p "$upper" "$work" "$target"
if ! mountpoint -q "$target"; then
  mount -t overlay overlay \
    -o "nodev,nosuid,lowerdir=$lower,upperdir=$upper,workdir=$work" \
    "$target"
fi
"#;

const EXEC_SCRIPT: &str = r#"set -eu
state=/wreckroom/state
upper="$state/upper"
work="$state/work"
lower="$1"
target="$2"
shell="$3"
shift 3
mkdir -p "$upper" "$work" "$target"
if ! mountpoint -q "$target"; then
  mount -t overlay overlay \
    -o "nodev,nosuid,lowerdir=$lower,upperdir=$upper,workdir=$work" \
    "$target"
fi
cd "$target"
if [ "$#" -eq 0 ]; then
  exec "$shell"
fi
exec "$@"
"#;

const HOLD_WORKSPACE_SCRIPT: &str = r#"set -eu
state=/wreckroom/state
upper="$state/upper"
work="$state/work"
lower="$1"
target="$2"
ready="$3"
stop="$4"
mkdir -p "$upper" "$work" "$target"
if ! mountpoint -q "$target"; then
  mount -t overlay overlay \
    -o "nodev,nosuid,lowerdir=$lower,upperdir=$upper,workdir=$work" \
    "$target"
fi
: > "$ready"
while [ ! -e "$stop" ]; do
  sleep 0.1
done
rm -f "$ready" "$stop"
"#;

struct WorkspaceMount {
    binary: OsString,
    sandbox: String,
    stop_marker: String,
    child: Option<Child>,
}

impl WorkspaceMount {
    fn start(binary: &OsString, session: &Session) -> Result<Self> {
        let token = Uuid::new_v4().simple().to_string();
        let ready_marker = format!("/wreckroom/state/.mount-ready-{token}");
        let stop_marker = format!("/wreckroom/state/.mount-stop-{token}");
        let mut child = Command::new(binary)
            .arg("exec")
            .arg("--no-tty")
            .arg(&session.sandbox_name)
            .arg("--")
            .arg("/bin/sh")
            .arg("-ec")
            .arg(HOLD_WORKSPACE_SCRIPT)
            .arg("wreckroom-copy-mount")
            .arg(&session.guest_source)
            .arg(&session.guest_workdir)
            .arg(&ready_marker)
            .arg(&stop_marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("launch merged-workspace mount keeper")?;

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child
                .try_wait()
                .context("inspect merged-workspace mount keeper")?
            {
                bail!("prepare merged workspace failed with {status}");
            }
            let running = Command::new(binary)
                .arg("ping")
                .arg(&session.sandbox_name)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            let ready = running
                && Command::new(binary)
                    .arg("exec")
                    .arg("--no-tty")
                    .arg(&session.sandbox_name)
                    .arg("--")
                    .arg("test")
                    .arg("-f")
                    .arg(&ready_marker)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success());
            if ready {
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("timed out preparing merged workspace");
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(Self {
            binary: binary.clone(),
            sandbox: session.sandbox_name.clone(),
            stop_marker,
            child: Some(child),
        })
    }

    fn finish(mut self) -> Result<()> {
        self.signal_stop()?;
        let status = self
            .child
            .take()
            .context("mount keeper process is missing")?
            .wait()
            .context("wait for mount keeper")?;
        if !status.success() {
            bail!("merged-workspace mount keeper failed with {status}");
        }
        Ok(())
    }

    fn signal_stop(&self) -> Result<()> {
        let status = Command::new(&self.binary)
            .arg("exec")
            .arg("--no-tty")
            .arg(&self.sandbox)
            .arg("--")
            .arg("touch")
            .arg(&self.stop_marker)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("signal merged-workspace mount keeper")?;
        if !status.success() {
            bail!("could not release merged-workspace mount keeper: {status}");
        }
        Ok(())
    }
}

impl Drop for WorkspaceMount {
    fn drop(&mut self) {
        if self.child.is_some() {
            let _ = self.signal_stop();
        }
        if let Some(mut child) = self.child.take() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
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

#[cfg(test)]
mod tests {
    use super::{EXEC_SCRIPT, HOLD_WORKSPACE_SCRIPT, WORKSPACE_SCRIPT};

    #[test]
    fn workspace_uses_overlayfs_without_eager_copy() {
        assert!(WORKSPACE_SCRIPT.contains("mount -t overlay overlay"));
        assert!(WORKSPACE_SCRIPT.contains("lowerdir=$lower"));
        assert!(WORKSPACE_SCRIPT.contains("upperdir=$upper"));
        assert!(WORKSPACE_SCRIPT.contains("workdir=$work"));
        assert!(WORKSPACE_SCRIPT.contains("nodev,nosuid"));
        assert!(!WORKSPACE_SCRIPT.contains("cp -a"));
        assert!(EXEC_SCRIPT.contains("exec \"$@\""));
        assert!(HOLD_WORKSPACE_SCRIPT.contains("while [ ! -e \"$stop\" ]"));
    }
}
