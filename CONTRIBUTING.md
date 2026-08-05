# Contributing

Wreckroom is in an early correctness-first phase. Issues with reproducible filesystem cases, platform behavior, and threat-boundary documentation are especially useful.

Before submitting a change:

```console
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
```

Keep unsafe capability expansion out of project-controlled configuration. New writeback behavior should include tests for concurrent host changes and symlink traversal.

By contributing, you agree that your contribution is licensed under Apache-2.0.
