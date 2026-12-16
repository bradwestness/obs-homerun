use crate::config::Config;
use crate::metrics::{DiagnosticsSnapshot, StreamMediaInfo};
use crate::probe::{sanitize_rtsp_url, IngestProbeReport, IngestProbeStatus};
use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
};
use std::sync::Arc;

/// Merge live `FFmpeg` stream metadata with RTSP `DESCRIBE` SDP fallback.
#[must_use]
pub fn effective_media(snap: &DiagnosticsSnapshot, probe: &IngestProbeReport) -> StreamMediaInfo {
    match &probe.status {
        IngestProbeStatus::Live(sdp_media) => snap.media.merged_with(sdp_media),
        IngestProbeStatus::Standby | IngestProbeStatus::Offline => {
            if snap.active_viewers > 0 {
                snap.media.clone()
            } else {
                StreamMediaInfo::default()
            }
        }
    }
}

/// Build the `/api/status` JSON diagnostics payload.
#[must_use]
pub fn build_status_json(config: &Config, probe: &IngestProbeReport) -> String {
    let snap = config.metrics.snapshot();
    let media = effective_media(&snap, probe);
    let ingest_state = match probe.status {
        IngestProbeStatus::Live(_) => "live",
        IngestProbeStatus::Standby => "standby",
        IngestProbeStatus::Offline => "offline",
    };

    let viewers: Vec<serde_json::Value> = snap
        .viewers
        .iter()
        .map(|v| {
            serde_json::json!({
                "id": v.id,
                "client_addr": v.client_addr,
                "client_label": v.client_label,
                "path": v.path,
                "state": v.state.label(),
                "connected_seconds": v.connected_for.as_secs(),
                "bytes_sent": v.bytes_sent,
                "bitrate_bps": v.bitrate_bps,
                "reconnects": v.reconnects,
            })
        })
        .collect();

    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "friendly_name": config.friendly_name,
        "channel_number": config.channel_number,
        "uptime_seconds": config.metrics.uptime().as_secs(),
        "mediamtx_state": config.metrics.mediamtx_state().label(),
        "ingest": {
            "source": sanitize_rtsp_url(&config.rtsp_source),
            "tcp_reachable": probe.tcp_reachable,
            "state": ingest_state,
            "latency_ms": probe.latency_ms,
        },
        "stream_health": {
            "video_codec": media.video_codec,
            "video_resolution": media.video_resolution,
            "video_fps": media.video_fps,
            "audio_codec": media.audio_codec,
            "audio_sample_rate": media.audio_sample_rate,
            "audio_channels": media.audio_channels,
            "audio_output_codec": config.audio_codec,
            "audio_output_bitrate": config.audio_bitrate,
            "aggregate_bitrate_bps": snap.aggregate_bitrate_bps,
            "peak_bitrate_bps": snap.peak_bitrate_bps,
            "total_bytes_streamed": snap.total_bytes_streamed,
            "reconnect_attempts": snap.total_reconnect_attempts,
            "reconnect_successes": snap.total_reconnect_successes,
            "last_error": snap.last_error,
        },
        "active_viewers": snap.active_viewers,
        "total_connections": snap.total_connections,
        "viewers": viewers,
    })
    .to_string()
}

pub async fn handle_status_json(State(config): State<Arc<Config>>) -> impl IntoResponse {
    let probe = config.probe_ingest().await;
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            ),
        ],
        build_status_json(&config, &probe),
    )
}
