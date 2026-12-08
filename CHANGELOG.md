# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- Standardized repository hygiene: added Clippy complexity thresholds (`clippy.toml`, `cognitive_complexity`), enforced 500-line file-size gate in CI, added `cargo doc` warnings-as-errors gate, Dependabot, governance docs, and the `review-loop` workflow skill.

## [1.1.2] - 2026-11-28

### Fixed
- Pass `--force` to `git fetch --tags` in release CI for annotated tags.

## [1.1.1] - 2026-11-28

### Changed
- Adopted vendored Pico CSS for the built-in status page.

## [1.1.0] - 2026-11-28

### Added
- Built-in live Maud + HTMX status page for monitoring OBS ingest and active TV viewers.

## [1.0.3] - 2026-10-07

### Changed
- Normalized project description and metadata across package and container definitions.

## [1.0.2] - 2026-10-07

### Changed
- Enabled pedantic Clippy lints, strict `rustfmt` autoformatting, and CI enforcement.

## [1.0.1] - 2026-10-07

### Added
- Connection hardening, MediaMTX background supervision, and cross-platform binary discovery.

## [1.0.0] - 2026-10-07

### Added
- Initial pure-Rust implementation of OBS HomeRun: unified RTMP/MediaMTX ingest, SSDP/UPnP/DLNA virtual HDTV tuner emulation, FFmpeg ATSC MPEG-TS remuxer, and multi-arch (`linux/amd64`, `linux/arm64`) container image.
