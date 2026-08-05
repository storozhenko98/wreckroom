# Architecture

## Trust model

The host-side `wreckroom` process is trusted. The guest, its root user, the selected OCI image, the project contents, and the command are untrusted.

The host source directory enters the VM only through a read-only Microsandbox directory mount. Guest-private writes land on a dedicated ext4 named volume. The host-side CLI exports that private workspace into `~/.wreckroom/sessions/<id>/result`, compares it with a launch manifest, and performs writeback.

The guest never receives a writable mount of the source directory.

## Session lifecycle

1. Canonicalize the current host directory.
2. Hash files and record types, modes, sizes, safe symlink targets, and SHA-256 digests.
3. Create a uniquely named Microsandbox sandbox and ext4 volume.
4. Mount the current directory, or its parent for `--inherit`, read-only with `nodev` and `nosuid`.
5. Copy the current directory into `/wreckroom/state/workspace` on the private disk.
6. Bind-mount that workspace at `/work/<current>` or over the inherited parent's child path.
7. Attach the user's terminal to the requested command.
8. Safely copy the private workspace out through Microsandbox's filesystem API.
9. Compare the exported result with the baseline.
10. Review, apply, retain, or discard.

## Apply safety

For every session-touched path, Wreckroom compares the current host entry with the launch baseline. If both the host and session changed a path differently, normal apply stops before changing anything.

Deleting or replacing a directory also checks its entire current host subtree. This prevents a guest deletion from silently removing a host file created after launch.

Regular files are copied to a new file beside the target, synced, assigned their mode, and atomically renamed into place. Apply refuses to traverse a host symlink in a parent component. New absolute symlinks and relative symlinks that lexically escape the workspace are refused.

`--force` bypasses concurrent-host-change refusal. It does not bypass path-confinement or escaping-symlink checks.

## Parent inheritance

Without inheritance, the source is mounted at `/wreckroom/lower` and the private working copy at `/work/<current>`.

With inheritance, the host parent is mounted read-only at `/work/<parent>`. The private working copy is bind-mounted over `/work/<parent>/<current>`. Linux's nested mount resolution makes the current child private and writable while siblings continue to resolve through the read-only host mount.

## State

Wreckroom metadata lives under `~/.wreckroom` unless `WRECKROOM_HOME` is set. Microsandbox owns VM, image, and volume state under its own configured home.

A retained session has:

```text
~/.wreckroom/sessions/<id>/
├── session.json
├── baseline.json
└── result/
```

`wreckroom discard` removes the Microsandbox sandbox, private volume, and local Wreckroom session directory.

## Why the first version copies

The product target is a read-only VirtioFS lower directory plus an ext4 OverlayFS upper directory. The alpha first establishes writeback correctness with an eager private copy. This avoids making the initial release depend on nested OverlayFS behavior before its whiteout, rename, crash, and export semantics have a conformance suite.

The CLI and stored session contract are intended to survive the later switch to COW.
