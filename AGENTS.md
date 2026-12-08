# OBS HomeRun - Agent & Contributor Guidelines

This document provides essential instructions and guidelines for AI coding agents and contributors working in this repository.

---

## 1. Branch, Pull Request, and Release Tagging Workflow

All changes MUST land on `main` via short-lived, semantically named Pull Requests—never commit or push directly to `main`:

1. **Create a branch off up-to-date `main`:** Use conventional prefixes (`feat/<slug>`, `fix/<slug>`, `refactor/<slug>`, `perf/<slug>`, `chore/<slug>`, or `docs/<slug>`).
2. **Bump `version` in `Cargo.toml` when modifying application code** (`src/`, `Cargo.toml`, `Containerfile`, or runtime configs), update `Cargo.lock`, and document notable changes in `CHANGELOG.md`.
3. **Run all local verification gates** (`./scripts/check-file-sizes.sh`, `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`, `cargo test`), plus `.agents/skills/review-loop/` for non-trivial code changes.
4. **Open a Pull Request against `main`** (`gh pr create`), wait for all required CI checks (`Unit & Protocol Tests` and `Container & Stream Pipeline Validation`) to pass, then **squash-merge** (`gh pr merge --squash`). GitHub automatically deletes the merged remote branch.
5. **Clean up and tag releases on `main`:** Switch back to `main`, run `git pull --ff-only && git fetch --prune`, delete the merged local branch (`git branch -D <branch>`), and—when shipping an application release—create and push the matching annotated Git tag (`vX.Y.Z`):
   ```bash
   git tag -a vX.Y.Z -m "Release vX.Y.Z: Summary of changes"
   git push origin vX.Y.Z
   ```

### Why Tagging is Required
Our GitHub Actions workflow ([`.github/workflows/docker-publish.yml`](.github/workflows/docker-publish.yml)) publishes multi-arch container images to GitHub Container Registry (GHCR) and creates GitHub Releases:
* **Tagged pushes (`v*.*.*`)**: Inspects GHCR and GitHub Releases. If that version does not already exist, it builds and publishes multi-arch container releases (`:vX.Y.Z`, `:X.Y.Z`, `:X.Y`, `:latest`) and creates an official GitHub Release with release notes.
* **Idempotency & Branch/PR runs**: PRs and untagged `main` pushes run unit/protocol tests and container stream validation without publishing unversioned images or overwriting existing releases.
Without a Git tag on `main`, users and deployments pinning release versions will never receive updates.

---

## 2. Testing and Validation Runbook

Before committing or pushing any changes, run the full verification pipeline:

```bash
./scripts/check-file-sizes.sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo test
```

*(Strict `pedantic`, `nursery`, and `cognitive_complexity` Clippy lints with thresholds in `clippy.toml`, `unsafe_code = "forbid"`, and the 500-line per-file ceiling in `scripts/check-file-sizes.sh` are all enforced in CI.)*

### In Container (Optional Fallback)
If local Rust toolchains are not in host `PATH`, use the container runtime:

* **Code Formatting**:
  ```bash
  podman run --rm -v "$(pwd)":/src:Z -w /src rust:alpine sh -c "rustup component add rustfmt 2>/dev/null; cargo fmt --check"
  ```
* **Pedantic Clippy Linter Check**:
  ```bash
  podman run --rm -v "$(pwd)":/src:Z -w /src rust:alpine sh -c "rustup component add clippy 2>/dev/null; cargo clippy --all-targets --all-features -- -D warnings"
  ```
* **Unit & Protocol Tests**:
  ```bash
  podman run --rm -v "$(pwd)":/src:Z -w /src rust:alpine cargo test
  ```

---

## 3. Streaming and Process Resilience Guidelines

* **MediaMTX Supervision**:
  Embedded MediaMTX is managed by a background supervisor task in `src/main.rs`. MediaMTX binary discovery searches `MEDIAMTX_BIN`, alongside the executable, relative paths, the system `PATH` (`std::env::split_paths`), and standard system locations.
* **FFmpeg Demuxer Timeouts**:
  Always maintain `-timeout 5000000` (5-second socket timeout in microseconds) before `-i` in `src/stream.rs` to avoid blocking indefinitely on stalled or half-open RTSP connections.
* **MPEG-TS Stream Discontinuity**:
  Do not remove `-mpegts_flags +initial_discontinuity+resend_headers` in `src/stream.rs`. This enables smart TV decoders to absorb stream drops and broadcaster restarts without triggering player errors or lost signal screens.
