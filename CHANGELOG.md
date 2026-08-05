# Changelog

All notable changes will be documented here.

## 0.2.0 - 2026-08-05

- Replaced the eager workspace copy with a read-only VirtioFS lower layer and a persistent ext4 OverlayFS upper/work layer.
- Added merged-view export so additions, modifications, renames, and whiteout-backed deletions survive review and apply.
- Added interactive Homebrew installation of Microsandbox when the managed `msb` dependency is absent.
- Added startup update prompts, `wreckroom update`, a checksum-verifying shell installer, and multi-platform GitHub releases.

## 0.1.0 - 2026-08-05

- Initial correctness-first alpha.
- Added private microVM workspace sessions through Microsandbox.
- Added arbitrary command and interactive shell execution.
- Added read-only parent inheritance with a shadowed private current directory.
- Added review, conflict-safe apply, retained sessions, and discard.
- Added Apple Silicon and Linux x86_64/arm64 platform gates.
- Added user TOML configuration and network-off defaults.
