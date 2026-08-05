# Security policy

Wreckroom is an early alpha and has not received an independent security audit. Do not use it as the sole boundary for highly sensitive or hostile workloads.

## Reporting a vulnerability

Please use GitHub's private vulnerability reporting for this repository. Do not open a public issue with exploit details or sensitive data.

Include the Wreckroom and Microsandbox versions, host OS and architecture, reproduction steps, the expected boundary, and the observed impact.

## Intended boundaries

- The source directory is mounted read-only into the VM.
- Workspace changes remain on a private guest disk until host-side apply.
- Parent visibility is off unless `--inherit` is supplied.
- Networking is off unless enabled by configuration or `--net`.
- Host home, agent credentials, SSH agent, and Docker socket are not mounted.
- Apply refuses concurrent host conflicts and symlink-parent traversal by default.

## Not covered

- Side effects performed over an enabled network.
- Vulnerabilities in the host OS, hypervisor, Microsandbox, libkrun, guest kernel, or chosen OCI image.
- A malicious local user who can modify Wreckroom state or replace the configured `msb` executable.
- `--force` overwrites explicitly authorized by the user.
- Data intentionally exposed through `--inherit`.
