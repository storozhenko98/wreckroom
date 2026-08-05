# Wreckroom

[![CI](https://github.com/storozhenko98/wreckroom/actions/workflows/ci.yml/badge.svg)](https://github.com/storozhenko98/wreckroom/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/storozhenko98/wreckroom)](https://github.com/storozhenko98/wreckroom/releases/latest)

[Website](https://storozhenko98.github.io/wreckroom/) · [Latest release](https://github.com/storozhenko98/wreckroom/releases/latest)

Give any command a disposable copy of the current directory. Review what comes back.

```console
$ cd my-project
$ wreckroom run -- sh -c 'echo changed > app.txt; rm obsolete.txt'
Ready: /code/my-project is private; network disabled.
...
D  obsolete.txt
M  app.txt

[r]eview  [a]pply  [k]eep  [d]iscard >
```

Wreckroom runs the command inside a local [Microsandbox](https://github.com/superradcompany/microsandbox) microVM. The guest gets root and a private workspace; the source directory is mounted read-only. Nothing is written back until `wreckroom apply` or the interactive apply choice.

This is an early alpha. The isolation, read-only inheritance, copy-on-write workspace, export, diff, conflict detection, apply, and discard paths work.

## What works

- macOS on Apple Silicon;
- Linux x86_64 with KVM;
- Linux arm64 with KVM;
- any directory, with no Git or worktree requirement;
- interactive shells and arbitrary commands;
- network disabled by default, with `--net` as an explicit capability;
- `--inherit` for normal `../sibling` reads through a read-only parent mount;
- reviewable add, modify, delete, type, mode, and symlink changes;
- host-versus-session conflict detection;
- retained sessions and private workspace disks;
- TOML user configuration.

Intel Macs and Windows are intentionally not supported in this release.

## Install

The installer supports Apple Silicon macOS and KVM-enabled x86_64 or arm64 Linux. It downloads the matching binary from the [latest GitHub release](https://github.com/storozhenko98/wreckroom/releases/latest), verifies it against `SHA256SUMS`, and installs it to `~/.local/bin`:

```console
curl --proto '=https' --tlsv1.2 -LsSf https://storozhenko98.github.io/wreckroom/install.sh | sh
```

If `~/.local/bin` is not already on `PATH`, the installer adds it to the appropriate zsh, bash, fish, or POSIX shell profile. It also links Wreckroom into a safe, writable directory already on the current `PATH` when one is available. Otherwise, it prints the single `export PATH=...` command needed in the current terminal; new terminals work without additional setup.

Wreckroom requires [Microsandbox](https://github.com/superradcompany/microsandbox). If `msb` is missing, the installer and CLI offer to run Microsandbox's official cross-platform installer:

```console
curl -fsSL https://install.microsandbox.dev | sh
```

No Homebrew installation is required. On Linux, Microsandbox currently requires KVM, a glibc-based distribution, and glibc 2.39 or newer. An existing manual or Homebrew Microsandbox installation is accepted; set `WRECKROOM_MSB` when its executable is not named `msb`.

To install a specific release or directory:

```console
WRECKROOM_VERSION=v0.2.1 WRECKROOM_INSTALL_DIR="$HOME/bin" sh install.sh
```

Set `WRECKROOM_INSTALL_DEPS=0` to skip the installer dependency check, `WRECKROOM_ASSUME_YES=1` for non-interactive dependency installation, or `WRECKROOM_MODIFY_PATH=0` to leave shell profiles untouched.

Release builds check GitHub briefly when starting an interactive workspace and offer to update when a newer version exists. You can also check explicitly:

```console
wreckroom update
```

### Install from source

```console
git clone https://github.com/storozhenko98/wreckroom.git
cd wreckroom
cargo install --path .
wreckroom doctor
```

Rust 1.85 or newer is required when installing from source.

## Quick test

Use a throwaway directory for the first run:

```console
mkdir wreckroom-demo
cd wreckroom-demo
printf 'host version\n' > hello.txt

wreckroom run -- sh -c 'printf "guest version\n" > hello.txt; printf "new\n" > new.txt'
```

After the guest command exits, `hello.txt` on the host still contains `host version`. Choose review or keep the session, then use:

```console
wreckroom list
wreckroom changes
wreckroom apply
wreckroom discard
```

`changes`, `apply`, and `discard` use the newest session for the current directory when no ID is supplied. They also accept a full session ID or unambiguous prefix.

There is not a full-screen Wreckroom TUI yet. `wreckroom list` is the high-level session view; `msb ls`, `msb ps`, `msb inspect`, and `msb metrics` expose lower-level VM status. Use `wreckroom discard` rather than `msb rm` for Wreckroom sessions so the VM, private volume, and Wreckroom metadata are removed together. A Lazydocker-style monitor is on the roadmap.

Wreckroom refuses to launch from the filesystem root or your home directory. Change into the specific directory you intend to isolate first; this prevents accidental whole-home scans and macOS privacy errors from protected folders such as `~/.Trash`.

## Parent inheritance

Suppose the host contains:

```text
product/
├── app/
└── shared/
```

From `product/app`:

```console
wreckroom --inherit run -- sh -c 'cp ../shared/example.json .'
```

Inside the guest, `product` is a read-only mount and a writable OverlayFS view of `app` is mounted over its original child path. `../shared` therefore works normally, but an attempted write to it fails with a read-only-filesystem error. `--inherit` is never implicit because the parent may contain secrets or unrelated projects.

## Coding agents

Wreckroom is agent-neutral: an unknown subcommand is treated as the command to run, so these forms are equivalent:

```console
wreckroom claude
wreckroom run -- claude
```

The default Ubuntu image does not bundle agent CLIs or host credentials. For a first networked experiment, use an OCI image with the needed runtime and authenticate inside the VM. For example:

```console
wreckroom --net --image node:22-bookworm run -- npx -y @openai/codex
wreckroom --net --image node:22-bookworm run -- npx -y @anthropic-ai/claude-code
```

Wreckroom does not mount `~/.codex`, `~/.claude`, SSH agents, cloud credentials, the host Docker socket, or the host home directory. Destination-scoped host-side credential substitution is planned; silently copying credentials into the VM is not.

If a command needs flags that overlap with Wreckroom flags, use the explicit `run --` form.

## Configuration

Create and inspect the user configuration:

```console
wreckroom config init
wreckroom config path
wreckroom config show
```

The default file at `~/.wreckroom/config.toml` is:

```toml
[vm]
image = "ubuntu:24.04"
cpus = 4
memory = "4G"
disk = "12G"
shell = "/bin/bash"
msb_bin = "msb"

[workspace]
writeback = "ask"

[network]
enabled = false
```

The `WRECKROOM_HOME` environment variable relocates configuration and session metadata. `WRECKROOM_MSB` overrides the Microsandbox executable. Command-line `--image`, `--cpus`, `--memory`, `--disk`, `--net`, and `--no-net` overrides apply to a new session.

Project-controlled configuration is not accepted yet. When added, it will be request-only: a repository will not be able to grant itself parent mounts, credentials, networking, or automatic writeback.

## How it works

```text
host current directory (read-only mount)
              |
              | OverlayFS lower
              v
merged workspace inside one microVM <--- private ext4 upper/work disk
              |
              | command runs as guest root
              v
safe copy-out -> diff/conflict check -> explicit host apply
```

With `--inherit`, the parent is mounted read-only at `/work/<parent>` and the merged current-directory workspace is mounted over `/work/<parent>/<current>`.

Wreckroom uses Microsandbox for the VM, OCI image, read-only host mount, private ext4 volume, terminal attachment, and file export. Wreckroom owns baseline manifests, session metadata, change review, conflict checks, and writeback.

See [Architecture](docs/ARCHITECTURE.md) for the trust boundaries and [Roadmap](docs/ROADMAP.md) for planned environment and performance work.

## Safety boundaries and alpha limitations

- The host source is never mounted writable. Apply is performed by the host-side Wreckroom process.
- Network access can cause external side effects that filesystem discard cannot undo.
- `--inherit` reveals the readable parent tree to the guest.
- Microsandbox is beta software. A separate guest kernel is a stronger boundary than a shared-kernel container, but Wreckroom does not claim perfect security.
- Startup does not copy source contents into the private disk, but baseline conflict protection still reads and hashes every source file. Very large dependency trees can therefore take time to scan.
- The read-only lower mount is live rather than a point-in-time snapshot. Concurrent host changes can become visible in the guest until that path is copied up; apply still checks the launch baseline and refuses divergent writes.
- Paths must be valid UTF-8. Files, directories, and symlinks are supported; sockets, devices, and other special files are rejected.
- Absolute or workspace-escaping symlinks are refused during apply. Microsandbox may also refuse them during safe copy-out.
- File contents, Unix modes, directories, and safe symlinks are handled. Hard-link identity, ACLs, extended attributes, ownership, and original timestamps are not preserved yet.
- Apply is conflict-checked and atomic per regular file, not an all-or-nothing transaction across the entire tree.
- Retained VM disks consume space until `wreckroom discard` is run.

Please report security issues according to [SECURITY.md](SECURITY.md), not in a public issue.

## Development

```console
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
sh scripts/test-installer.sh
```

The unit suite exercises manifest changes, ordinary apply, conflict refusal, directory-deletion conflicts, symlink escape refusal, forced type replacement, the COW setup contract, and update metadata. Releases are additionally exercised end to end against Microsandbox on Apple Silicon for default isolation, merged-view review/apply/discard, conflict refusal, and read-only parent inheritance.

With Microsandbox installed, rerun the destructive-behavior smoke test in an automatically cleaned temporary directory:

```console
./scripts/e2e.sh
```

## License

Apache License 2.0. See [LICENSE](LICENSE).
