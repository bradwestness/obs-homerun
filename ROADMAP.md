# Roadmap

Forward-looking priorities ordered by impact. Completed items move to [CHANGELOG.md](CHANGELOG.md).

## Now

- Harden RTSP/FFmpeg reconnect and viewer-disconnect cleanup under flaky Wi-Fi and broadcaster restarts.
- Expand live status UI diagnostics (bitrates, audio/video stream health, active viewer sessions).

## Next

- Optional multi-channel virtual tuner lineup (e.g., multiple OBS RTMP stream keys mapped to `1.1`, `1.2`, ...).
- Optional HEVC / H.265 stream-copy passthrough profile for 4K HDR Smart TVs.

## Later

- Interactive status UI controls for runtime buffer tuning and diagnostic stream probes.
- Prebuilt native binaries for Linux, macOS, and Windows alongside container images.
