use std::{
    env,
    io::{self, IsTerminal, Write},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};
use semver::Version;
use serde::Deserialize;

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/storozhenko98/wreckroom/releases/latest";
const INSTALLER: &[u8] = include_bytes!("../install.sh");

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
}

pub fn check_and_prompt() -> Result<bool> {
    if cfg!(debug_assertions) || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(false);
    }
    let Some((tag, latest)) = latest_release(false)? else {
        return Ok(false);
    };
    let current = current_version()?;
    if latest <= current {
        return Ok(false);
    }

    print!("Wreckroom {latest} is available (current {current}). Update now? [Y/n] ");
    io::stdout().flush().context("flush update prompt")?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .context("read update prompt")?;
    if !matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "" | "y" | "yes"
    ) {
        return Ok(false);
    }

    install(&tag)?;
    println!("Updated to Wreckroom {latest}. Restart Wreckroom to use it.");
    Ok(true)
}

pub fn update_now() -> Result<i32> {
    let (tag, latest) =
        latest_release(true)?.context("GitHub did not return a published Wreckroom release")?;
    let current = current_version()?;
    if latest <= current {
        println!("Wreckroom {current} is already up to date.");
        return Ok(0);
    }

    println!("Updating Wreckroom {current} to {latest}...");
    install(&tag)?;
    println!("Updated to Wreckroom {latest}. Restart Wreckroom to use it.");
    Ok(0)
}

fn current_version() -> Result<Version> {
    Version::parse(env!("CARGO_PKG_VERSION")).context("parse compiled Wreckroom version")
}

fn latest_release(required: bool) -> Result<Option<(String, Version)>> {
    let output = match Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--tlsv1.2",
            "-fsSL",
            "--max-time",
            "3",
            LATEST_RELEASE_API,
        ])
        .output()
    {
        Ok(output) => output,
        Err(error) if !required && error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("launch curl for update check"),
    };
    if !output.status.success() {
        if required {
            bail!("GitHub release check failed with {}", output.status);
        }
        return Ok(None);
    }
    let release: Release =
        serde_json::from_slice(&output.stdout).context("parse GitHub release")?;
    let version = parse_tag(&release.tag_name)?;
    Ok(Some((release.tag_name, version)))
}

fn parse_tag(tag: &str) -> Result<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag))
        .with_context(|| format!("release tag `{tag}` is not semantic versioning"))
}

fn install(tag: &str) -> Result<()> {
    let executable = env::current_exe().context("locate current Wreckroom executable")?;
    let install_dir = executable
        .parent()
        .context("current Wreckroom executable has no parent directory")?;
    let mut child = Command::new("sh")
        .arg("-s")
        .env("WRECKROOM_VERSION", tag)
        .env("WRECKROOM_INSTALL_DIR", install_dir)
        .env("WRECKROOM_INSTALL_DEPS", "0")
        .env("WRECKROOM_ASSUME_YES", "1")
        .stdin(Stdio::piped())
        .spawn()
        .context("launch embedded Wreckroom installer")?;
    child
        .stdin
        .take()
        .context("open installer input")?
        .write_all(INSTALLER)
        .context("write embedded Wreckroom installer")?;
    let status = child.wait().context("wait for Wreckroom installer")?;
    if !status.success() {
        bail!("Wreckroom installer failed with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prefixed_and_plain_release_tags() -> Result<()> {
        assert_eq!(parse_tag("v1.2.3")?, Version::new(1, 2, 3));
        assert_eq!(parse_tag("2.0.0-beta.1")?.to_string(), "2.0.0-beta.1");
        Ok(())
    }

    #[test]
    fn embedded_installer_has_release_and_checksum_contract() {
        let installer = String::from_utf8_lossy(INSTALLER);
        assert!(installer.contains("WRECKROOM_VERSION"));
        assert!(installer.contains("SHA256SUMS"));
        assert!(installer.contains("https://install.microsandbox.dev"));
        assert!(installer.contains("Added %s to PATH"));
        assert!(!installer.contains("brew install"));
    }
}
