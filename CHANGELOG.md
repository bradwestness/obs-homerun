# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.2.0] - 2026-12-16

### Added
- Hardened RTSP/FFmpeg reconnect pipeline with bounded exponential backoff, proactive read/write stall timeouts, instant HTTP body drop-guard viewer disconnect cancellation, guaranteed `FFmpeg` child kill-and-reap cleanup, and graceful server shutdown stream teardown.
- Pure-Rust non-blocking RTSP `DESCRIBE` + SDP ingest probe (`src/probe.rs`) that detects live OBS feeds and video/audio codecs with zero idle `FFmpeg` overhead.
- Expanded live status dashboard (`/` and `/ui/status`) and new `/api/status` JSON diagnostics endpoint displaying real-time and peak egress bitrates, audio/video stream health, reconnect resilience stats, and active TV viewer sessions.
- Configurable resilience environment variables: `RECONNECT_GRACE_SECONDS`, `STREAM_READ_TIMEOUT_SECONDS`, `STREAM_WRITE_TIMEOUT_SECONDS`, `MAX_VIEWERS`, and `FFMPEG_BIN`.
- Skeuomorphic 1970s/80s living-room project site (`site/`) featuring an interactive woodgrain rabbit-ears CRT television, walnut wood paneling, deep-pile shag carpet, and clickable living-room errata (woodgrain TV remote, stray AA batteries, VHS tape, NES controller, and RF switch).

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
