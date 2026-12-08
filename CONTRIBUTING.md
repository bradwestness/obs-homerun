# Contributing to OBS HomeRun

Thank you for your interest in contributing to **OBS HomeRun**!

## Prerequisites

- Rust stable toolchain (`rustfmt`, `clippy`)
- `ffmpeg` (for stream pipeline tests)
- Optional: Docker or Podman for container build and end-to-end stream validation

## Local Verification

Before opening a pull request, run the full verification suite:

```bash
./scripts/check-file-sizes.sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo test
```

## Pull Request Workflow

1. Create a short-lived, semantically named branch from `main` (`feat/<slug>`, `fix/<slug>`, `refactor/<slug>`, `perf/<slug>`, `chore/<slug>`, or `docs/<slug>`).
2. Keep changes focused, well-tested, and within file-size and complexity guardrails (`AGENTS.md`).
3. Update `CHANGELOG.md` under `## [Unreleased]` for notable user-facing changes (and `ROADMAP.md` / `docs/` when applicable).
4. Open a pull request against `main` describing the motivation, changes, and verification results. All PRs are squash-merged once required CI checks pass.
