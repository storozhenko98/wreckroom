use std::{
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::{
    apply,
    config::{self, Config, Writeback},
    manifest::{self, Manifest},
    msb::Msb,
    session::{self, Session, SessionStatus},
    updater,
};

#[derive(Debug, Parser)]
#[command(
    name = "wreckroom",
    version,
    about = "Give any command a disposable copy of the current directory",
    long_about = "Wreckroom runs a command inside a Microsandbox microVM. The current directory becomes a copy-on-write guest workspace; the host is changed only by an explicit apply. Unknown subcommands are treated as commands to run, so `wreckroom claude` works."
)]
struct Cli {
    /// Expose the parent directory read-only while keeping the current directory private.
    #[arg(long, global = true)]
    inherit: bool,

    /// Enable guest networking for this session.
    #[arg(long, global = true, conflicts_with = "no_net")]
    net: bool,

    /// Disable guest networking even if user configuration enables it.
    #[arg(long, global = true)]
    no_net: bool,

    /// Override the OCI image for this session.
    #[arg(long, global = true)]
    image: Option<String>,

    /// Override virtual CPU count.
    #[arg(long, global = true)]
    cpus: Option<u16>,

    /// Override VM memory, for example 4G.
    #[arg(long, global = true)]
    memory: Option<String>,

    /// Override private workspace disk size, for example 12G.
    #[arg(long, global = true)]
    disk: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a command, or an interactive shell when no command is supplied.
    Run(RunArgs),
    /// List Wreckroom sessions.
    List,
    /// Refresh and show a session's unmerged changes.
    Changes(SessionArgs),
    /// Apply a session's changes to its host directory.
    Apply(ApplyArgs),
    /// Destroy a sandbox, its private disk, and local session data.
    Discard(SessionArgs),
    /// Check host and Microsandbox readiness.
    Doctor,
    /// Install the newest Wreckroom release over this executable.
    Update,
    /// Inspect or initialize user configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

#[derive(Debug, Args)]
struct RunArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<OsString>,
}

#[derive(Debug, Args)]
struct SessionArgs {
    /// Session ID or unambiguous prefix. Defaults to the newest session for the CWD.
    session: Option<String>,
}

#[derive(Debug, Args)]
struct ApplyArgs {
    /// Session ID or unambiguous prefix. Defaults to the newest session for the CWD.
    session: Option<String>,

    /// Overwrite paths changed independently on the host.
    #[arg(long)]
    force: bool,
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Print the effective user configuration.
    Show,
    /// Create the default configuration without overwriting an existing file.
    Init,
    /// Print the user configuration path.
    Path,
}

pub fn run() -> Result<i32> {
    let mut cli = Cli::parse();
    let command = cli.command.take();
    if matches!(
        command,
        Some(Command::Run(_)) | Some(Command::External(_)) | None
    ) && updater::check_and_prompt().unwrap_or_else(|error| {
        eprintln!("wreckroom: update check skipped: {error:#}");
        false
    }) {
        return Ok(0);
    }
    match command {
        Some(Command::List) => list_sessions(),
        Some(Command::Changes(args)) => show_changes(args.session.as_deref()),
        Some(Command::Apply(args)) => apply_session(args.session.as_deref(), args.force),
        Some(Command::Discard(args)) => discard_session(args.session.as_deref()),
        Some(Command::Doctor) => doctor(),
        Some(Command::Update) => updater::update_now(),
        Some(Command::Config { command }) => config_command(command),
        Some(Command::Run(args)) => start_session(&cli, args.command),
        Some(Command::External(command)) => start_session(&cli, command),
        None => start_session(&cli, Vec::new()),
    }
}

fn start_session(cli: &Cli, command: Vec<OsString>) -> Result<i32> {
    check_platform()?;
    let source = std::env::current_dir()
        .context("read current directory")?
        .canonicalize()
        .context("resolve current directory")?;
    let home = dirs::home_dir().map(|path| path.canonicalize().unwrap_or(path));
    validate_source(&source, home.as_deref())?;

    let mut config = config::load()?;
    apply_overrides(cli, &mut config)?;
    let msb = Msb::new(&config);
    let version = msb.ensure_available()?;
    println!("Microsandbox: {version}");

    println!("Recording baseline for {}...", source.display());
    let baseline = Manifest::scan(&source)?;
    let mut session = Session::new(
        source,
        cli.inherit,
        config.network.enabled,
        config.vm.image.clone(),
        &command,
    )?;
    session.save()?;
    session.save_baseline(&baseline)?;

    println!("Creating session {}...", session.id);
    if let Err(error) = msb
        .create(&session, &config)
        .and_then(|_| msb.prepare_workspace(&session))
    {
        session.status = SessionStatus::Failed;
        session.save()?;
        return Err(error).context(format!(
            "session state was kept; inspect or remove it with `wreckroom discard {}`",
            session.id
        ));
    }

    session.status = SessionStatus::Running;
    session.save()?;
    println!(
        "Ready: {} is private{}; network {}.",
        session.source.display(),
        if session.inherit {
            ", parent is read-only"
        } else {
            ""
        },
        if session.network {
            "enabled"
        } else {
            "disabled"
        }
    );

    let exit_code = msb.exec(&session, &command, &config.vm.shell)?;
    session.exit_code = Some(exit_code);
    println!("\nExporting private workspace for review...");
    let result_path = match session.export_result(&msb) {
        Ok(path) => path,
        Err(error) => {
            session.status = SessionStatus::Failed;
            session.save()?;
            return Err(error).context(format!(
                "command exited with {exit_code}, but the result export failed; session {} was kept",
                session.id
            ));
        }
    };
    session.status = SessionStatus::Ready;
    session.save()?;

    let result = Manifest::scan(&result_path)?;
    manifest::print_changes(&baseline, &result, &session.source, &result_path, false)?;
    println!("Session: {}", session.id);

    if config.workspace.writeback == Writeback::Ask && io::stdin().is_terminal() {
        prompt_for_action(&mut session, &msb, &baseline, &result_path)?;
    } else {
        println!(
            "Kept for review. Run `wreckroom changes {}` and `wreckroom apply {}`.",
            session.id, session.id
        );
    }
    Ok(exit_code)
}

fn prompt_for_action(
    session: &mut Session,
    msb: &Msb,
    baseline: &Manifest,
    result_path: &std::path::Path,
) -> Result<()> {
    loop {
        print!("[r]eview  [a]pply  [k]eep  [d]iscard > ");
        io::stdout().flush().context("flush prompt")?;
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer)? == 0 {
            println!("keep");
            return Ok(());
        }
        match answer.trim().to_ascii_lowercase().as_str() {
            "r" | "review" => {
                let result = Manifest::scan(result_path)?;
                manifest::print_changes(baseline, &result, &session.source, result_path, true)?;
            }
            "a" | "apply" => {
                let outcome = apply::apply(&session.source, result_path, baseline, false)?;
                session.status = SessionStatus::Applied;
                session.save()?;
                println!(
                    "Applied {} path(s). Session retained until `wreckroom discard {}`.",
                    outcome.changed_paths, session.id
                );
                return Ok(());
            }
            "d" | "discard" => {
                msb.remove(session)?;
                session.remove_local_state()?;
                println!("Discarded session {}.", session.id);
                return Ok(());
            }
            "k" | "keep" | "" => {
                println!(
                    "Kept. Run `wreckroom changes {}` or `wreckroom apply {}` later.",
                    session.id, session.id
                );
                return Ok(());
            }
            _ => eprintln!("Choose review, apply, keep, or discard."),
        }
    }
}

fn show_changes(id: Option<&str>) -> Result<i32> {
    let current = std::env::current_dir().context("read current directory")?;
    let session = session::resolve(id, &current)?;
    let config = config::load()?;
    let msb = Msb::new(&config);
    msb.ensure_available()?;
    let result_path = session.export_result(&msb)?;
    let baseline = session.load_baseline()?;
    let result = Manifest::scan(&result_path)?;
    manifest::print_changes(&baseline, &result, &session.source, &result_path, true)?;
    Ok(0)
}

fn apply_session(id: Option<&str>, force: bool) -> Result<i32> {
    let current = std::env::current_dir().context("read current directory")?;
    let mut session = session::resolve(id, &current)?;
    let config = config::load()?;
    let msb = Msb::new(&config);
    msb.ensure_available()?;
    let result_path = session.export_result(&msb)?;
    let baseline = session.load_baseline()?;
    let outcome = apply::apply(&session.source, &result_path, &baseline, force)?;
    session.status = SessionStatus::Applied;
    session.save()?;
    println!(
        "Applied {} path(s) from {}.",
        outcome.changed_paths, session.id
    );
    println!(
        "Session retained; remove it with `wreckroom discard {}`.",
        session.id
    );
    Ok(0)
}

fn discard_session(id: Option<&str>) -> Result<i32> {
    let current = std::env::current_dir().context("read current directory")?;
    let session = session::resolve(id, &current)?;
    let config = config::load()?;
    let msb = Msb::new(&config);
    msb.ensure_available()?;
    msb.remove(&session)?;
    session.remove_local_state()?;
    println!("Discarded session {}.", session.id);
    Ok(0)
}

fn list_sessions() -> Result<i32> {
    let sessions = session::list()?;
    if sessions.is_empty() {
        println!("No Wreckroom sessions.");
        return Ok(0);
    }
    println!("{:<25} {:<10} {:<7} SOURCE", "SESSION", "STATUS", "INHERIT");
    for session in sessions {
        println!(
            "{:<25} {:<10} {:<7} {}",
            session.id,
            format!("{:?}", session.status).to_ascii_lowercase(),
            if session.inherit { "yes" } else { "no" },
            session.source.display()
        );
    }
    Ok(0)
}

fn doctor() -> Result<i32> {
    let config = config::load()?;
    println!("Host: {} {}", std::env::consts::OS, std::env::consts::ARCH);
    match check_platform() {
        Ok(()) => println!("Platform: supported"),
        Err(error) => println!("Platform: unsupported ({error})"),
    }
    if std::env::consts::OS == "linux" {
        let kvm = PathBuf::from("/dev/kvm");
        println!("KVM: {}", if kvm.exists() { "present" } else { "missing" });
    }
    let msb = Msb::new(&config);
    match msb.version() {
        Ok(version) => println!("Microsandbox: {version}"),
        Err(error) => println!("Microsandbox: unavailable ({error:#})"),
    }
    println!("Config: {}", config::config_path()?.display());
    println!("State: {}", config::wreckroom_home()?.display());
    Ok(0)
}

fn config_command(command: ConfigCommand) -> Result<i32> {
    match command {
        ConfigCommand::Show => {
            let config = config::load()?;
            print!("{}", toml::to_string_pretty(&config)?);
        }
        ConfigCommand::Init => {
            let path = config::init()?;
            println!("Created {}", path.display());
        }
        ConfigCommand::Path => println!("{}", config::config_path()?.display()),
    }
    Ok(0)
}

fn apply_overrides(cli: &Cli, config: &mut Config) -> Result<()> {
    if let Some(image) = &cli.image {
        config.vm.image.clone_from(image);
    }
    if let Some(cpus) = cli.cpus {
        config.vm.cpus = cpus;
    }
    if let Some(memory) = &cli.memory {
        config.vm.memory.clone_from(memory);
    }
    if let Some(disk) = &cli.disk {
        config.vm.disk.clone_from(disk);
    }
    if cli.net {
        config.network.enabled = true;
    } else if cli.no_net {
        config.network.enabled = false;
    }
    config::validate(config)
}

fn check_platform() -> Result<()> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") | ("linux", "x86_64") | ("linux", "aarch64") => Ok(()),
        ("macos", _) => bail!("Intel macOS is not supported; Wreckroom requires Apple Silicon"),
        (os, arch) => bail!("unsupported host platform: {os}/{arch}"),
    }
}

fn validate_source(source: &Path, home: Option<&Path>) -> Result<()> {
    if source.parent().is_none() {
        bail!("refusing to virtualize the filesystem root");
    }
    if home.is_some_and(|home| source == home) {
        bail!(
            "refusing to virtualize your home directory ({}); change into the project or directory you want to isolate, then run `wreckroom` there",
            source.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_subcommand_becomes_guest_command() -> Result<()> {
        let cli = Cli::try_parse_from([
            "wreckroom",
            "--inherit",
            "claude",
            "--dangerously-skip-permissions",
        ])?;
        assert!(cli.inherit);
        match cli.command {
            Some(Command::External(parts)) => {
                assert_eq!(
                    parts,
                    vec![
                        OsString::from("claude"),
                        OsString::from("--dangerously-skip-permissions")
                    ]
                );
            }
            other => panic!("expected external command, got {other:?}"),
        }
        Ok(())
    }

    #[test]
    fn explicit_run_preserves_flag_like_arguments() -> Result<()> {
        let cli = Cli::try_parse_from(["wreckroom", "run", "--", "git", "--version"])?;
        match cli.command {
            Some(Command::Run(args)) => {
                assert_eq!(
                    args.command,
                    vec![OsString::from("git"), OsString::from("--version")]
                );
            }
            other => panic!("expected run command, got {other:?}"),
        }
        Ok(())
    }

    #[test]
    fn refuses_home_directory_as_workspace() {
        let home = Path::new("/Users/example");
        let error = validate_source(home, Some(home)).expect_err("home should be refused");
        assert!(error.to_string().contains("home directory"));
        assert!(error.to_string().contains("change into the project"));
    }

    #[test]
    fn accepts_directory_below_home() -> Result<()> {
        validate_source(
            Path::new("/Users/example/Code/project"),
            Some(Path::new("/Users/example")),
        )
    }
}
