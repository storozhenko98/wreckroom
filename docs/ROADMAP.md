# Roadmap

## 0.1: correctness-first alpha

- Apple Silicon and Linux x86_64/arm64 platform gates.
- Guest-private eager workspace copy.
- Read-only source and opt-in parent inheritance.
- Arbitrary commands and interactive terminals.
- Network off by default.
- Review, conflict-safe apply, retention, and discard.
- User TOML configuration.

## 0.2: fast COW workspace

- VirtioFS read-only lower plus private ext4 OverlayFS upper/work.
- Whiteout-aware change enumeration and export.
- Crash and restart recovery for the merged mount.
- A filesystem conformance corpus covering files, directories, renames, deletion, modes, symlinks, binaries, and concurrent host changes.
- Cold and warm p50/p95 shell-ready benchmarks on all supported host architectures.

## 0.3: agent-ready environments

- Versioned Wreckroom OCI image with common development runtimes.
- Private Docker daemon profile and a dedicated ext4 Docker data volume.
- Destination-scoped host-side credential substitution.
- Explicit port publishing and network allowlists.
- Trusted grants stored outside repositories.

## Later

- Monitor TUI centered on unmerged changes, conflicts, capabilities, disk use, processes, and logs.
- Reusable environment snapshots.
- Project request files that cannot broaden permissions.
- Signed release artifacts, Homebrew tap, and Linux packages.

Wreckroom will not become a model router, chat client, worktree manager, cloud sandbox, or agent orchestrator. Those can invoke it through the CLI.
