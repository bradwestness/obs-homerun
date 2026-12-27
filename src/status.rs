pub use crate::assets::{handle_htmx_js, handle_logo_png, handle_pico_css, handle_style_css};
use crate::config::{Config, MediaMtxState};
pub use crate::format::format_uptime;
use crate::metrics::{
    format_bitrate, format_bytes, DiagnosticsSnapshot, StreamMediaInfo, ViewerState,
};
pub use crate::probe::{
    parse_rtsp_host_port, probe_rtsp_ingest, probe_rtsp_reachable, sanitize_rtsp_url,
    IngestProbeReport, IngestProbeStatus,
};
pub use crate::status_api::{build_status_json, effective_media, handle_status_json};
use axum::{extract::State, response::Html as AxumHtml};
use maud::{html, Html, DOCTYPE};
use std::sync::Arc;

fn stream_health_badge(
    snap: &DiagnosticsSnapshot,
    probe: &IngestProbeReport,
    media: &StreamMediaInfo,
) -> (&'static str, &'static str) {
    let any_reconnecting = snap
        .viewers
        .iter()
        .any(|v| matches!(v.state, ViewerState::Reconnecting(_)));

    if any_reconnecting {
        return ("pill warn", "Reconnecting");
    }
    if snap.active_viewers > 0 {
        if media.has_video() && media.has_audio() {
            return ("pill ok", "Healthy · A/V Locked");
        }
        if media.has_video() {
            return ("pill warn", "Degraded · No Audio");
        }
        return ("pill ok", "Streaming");
    }
    match probe.status {
        IngestProbeStatus::Live(_) => ("pill ok", "OBS Live · Standby"),
        IngestProbeStatus::Standby => ("pill", "Standby · Waiting for OBS"),
        IngestProbeStatus::Offline => ("pill err", "Offline · RTSP Unreachable"),
    }
}

fn live_pill(snap: &DiagnosticsSnapshot, probe: &IngestProbeReport, oob: bool) -> Html {
    let any_reconnecting = snap
        .viewers
        .iter()
        .any(|v| matches!(v.state, ViewerState::Reconnecting(_)));

    let (class, text) = if any_reconnecting {
        (
            "pill warn",
            "RECONNECTING · Broadcaster Recovery".to_string(),
        )
    } else if snap.active_viewers > 0 {
        let noun = if snap.active_viewers == 1 {
            "viewer"
        } else {
            "viewers"
        };
        let rate = format_bitrate(snap.aggregate_bitrate_bps);
        (
            "pill ok",
            format!("LIVE · {} {noun} · {rate}", snap.active_viewers),
        )
    } else {
        match probe.status {
            IngestProbeStatus::Live(_) => ("pill ok", "OBS LIVE · Ready for TV".to_string()),
            IngestProbeStatus::Standby => ("pill ok", "READY · Standby".to_string()),
            IngestProbeStatus::Offline => ("pill warn", "WAITING · RTSP Offline".to_string()),
        }
    };

    html! {
        span id="live-pill" class=(class) hx-swap-oob=[oob.then_some("true")] {
            (text)
        }
    }
}

fn render_stream_health_section(
    config: &Config,
    snap: &DiagnosticsSnapshot,
    probe: &IngestProbeReport,
    media: &StreamMediaInfo,
) -> Html {
    let (health_class, health_label) = stream_health_badge(snap, probe, media);
    let video_text = if media.has_video() {
        media.video_summary()
    } else if snap.active_viewers == 0 && !matches!(probe.status, IngestProbeStatus::Live(_)) {
        "Idle (waiting for stream)".to_string()
    } else {
        "Not detected".to_string()
    };
    let audio_in = if media.has_audio() {
        media.audio_summary()
    } else if snap.active_viewers == 0 && !matches!(probe.status, IngestProbeStatus::Live(_)) {
        "Idle".to_string()
    } else {
        "None detected".to_string()
    };
    let audio_out = if config.audio_codec == "copy" {
        "copy passthrough".to_string()
    } else {
        format!(
            "{} ({})",
            config.audio_codec.to_uppercase(),
            config.audio_bitrate
        )
    };
    let reconnect_summary = if snap.total_reconnect_attempts == 0 {
        "0 reconnects".to_string()
    } else {
        format!(
            "{} / {} recovered",
            snap.total_reconnect_successes, snap.total_reconnect_attempts
        )
    };

    html! {
        div class="diag-section" {
            div class="diag-subhead" {
                h3 { "Audio / Video Stream Health" }
                span class=(health_class) { (health_label) }
            }
            div class="stats-grid" {
                div class="stat" {
                    span class="stat-label" { "Live Egress Bitrate" }
                    span class="stat-val" { (format_bitrate(snap.aggregate_bitrate_bps)) }
                    span class="stat-sub" {
                        "Peak " (format_bitrate(snap.peak_bitrate_bps)) " · "
                        (format_bytes(snap.total_bytes_streamed)) " total"
                    }
                }
                div class="stat" {
                    span class="stat-label" { "Video Track" }
                    span class=(if media.has_video() { "stat-val ok-text" } else { "stat-val" }) {
                        (video_text)
                    }
                    span class="stat-sub" { "Stream-copy (-c:v copy + dump_extra)" }
                }
                div class="stat" {
                    span class="stat-label" { "Audio Track" }
                    span class=(if media.has_audio() { "stat-val ok-text" } else { "stat-val" }) {
                        (audio_in)
                    }
                    span class="stat-sub" { "Output: " (audio_out) }
                }
                div class="stat" {
                    span class="stat-label" { "Reconnect Resilience" }
                    span class="stat-val" { (reconnect_summary) }
                    span class="stat-sub" {
                        "Grace " (format!("{:.0}s", config.reconnect_grace.as_secs_f64()))
                        @if let Some(age) = snap.last_packet_age {
                            " · last packet " (format_uptime(age)) " ago"
                        }
                    }
                }
            }
            @if let Some(ref err) = snap.last_error {
                p class="diag-notice" {
                    strong { "Last ingest notice" }
                    @if let Some(age) = snap.last_error_age {
                        " (" (format_uptime(age)) " ago)"
                    }
                    ": " code { (err) }
                }
            }
        }
    }
}

fn render_viewers_section(snap: &DiagnosticsSnapshot) -> Html {
    html! {
        div class="diag-section" {
            div class="diag-subhead" {
                h3 { "Active Viewer Sessions" }
                span class="stat-sub" {
                    (snap.viewers.len()) " active · " (snap.total_connections) " total since boot"
                }
            }
            @if snap.viewers.is_empty() {
                p class="empty-sessions" {
                    "No TVs currently tuned in — FFmpeg is stopped (0.0% CPU / 0% GPU)."
                }
            } @else {
                div class="sessions-wrap" {
                    table class="sessions-table" {
                        thead {
                            tr {
                                th scope="col" { "Viewer" }
                                th scope="col" { "Channel" }
                                th scope="col" { "State" }
                                th scope="col" { "Bitrate" }
                                th scope="col" { "Transferred" }
                                th scope="col" { "Duration" }
                            }
                        }
                        tbody {
                            @for viewer in &snap.viewers {
                                @let state_class = match viewer.state {
                                    ViewerState::Streaming => "pill ok pill-sm",
                                    ViewerState::Connecting | ViewerState::Reconnecting(_) => "pill warn pill-sm",
                                };
                                tr {
                                    td {
                                        strong { "#" (viewer.id) " · " (viewer.client_label) }
                                        br;
                                        span class="stat-sub" { (viewer.client_addr) }
                                    }
                                    td { code { (viewer.path) } }
                                    td {
                                        span class=(state_class) { (viewer.state.label()) }
                                        @if viewer.reconnects > 0 {
                                            div class="stat-sub" { (viewer.reconnects) " reconnect(s)" }
                                        }
                                    }
                                    td { (format_bitrate(viewer.bitrate_bps)) }
                                    td { (format_bytes(viewer.bytes_sent)) }
                                    td { (format_uptime(viewer.connected_for)) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[must_use]
pub fn render_status_panel(config: &Config, probe: &IngestProbeReport, include_oob: bool) -> Html {
    let snap = config.metrics.snapshot();
    let media = effective_media(&snap, probe);
    let uptime = format_uptime(config.metrics.uptime());
    let mtx = config.metrics.mediamtx_state();
    let safe_rtsp = sanitize_rtsp_url(&config.rtsp_source);

    let (mtx_class, mtx_sub) = match mtx {
        MediaMtxState::EmbeddedRunning => ("stat-val ok-text", "Managed supervisor"),
        MediaMtxState::EmbeddedRestarting => ("stat-val warn-text", "Restarting engine"),
        MediaMtxState::External => ("stat-val", "External service"),
    };

    let (rtsp_class, rtsp_label) = match probe.status {
        IngestProbeStatus::Live(_) => ("stat-val ok-text", "OBS Feed Live"),
        IngestProbeStatus::Standby => ("stat-val ok-text", "Reachable · Standby"),
        IngestProbeStatus::Offline => ("stat-val warn-text", "Unreachable"),
    };

    let rtsp_sub = probe
        .latency_ms
        .map_or_else(|| safe_rtsp.clone(), |ms| format!("{safe_rtsp} ({ms} ms)"));

    html! {
        article
            id="status-panel"
            hx-get="/ui/status"
            hx-trigger="every 3s"
            hx-swap="outerHTML"
        {
            div class="card-head" {
                h2 { "Live Status" }
                button
                    type="button"
                    class="outline secondary"
                    hx-get="/ui/status"
                    hx-target="#status-panel"
                    hx-swap="outerHTML"
                {
                    "Refresh"
                }
            }

            div class="stats-grid" {
                div class="stat" {
                    span class="stat-label" { "Active TV Viewers" }
                    span class="stat-val" { (snap.active_viewers) }
                    span class="stat-sub" { (snap.total_connections) " total since boot" }
                }

                div class="stat" {
                    span class="stat-label" { "Uptime" }
                    span class="stat-val" { (uptime) }
                    span class="stat-sub" { "Polling every 3s" }
                }

                div class="stat" {
                    span class="stat-label" { "MediaMTX" }
                    span class=(mtx_class) { (mtx.label()) }
                    span class="stat-sub" { (mtx_sub) }
                }

                div class="stat" {
                    span class="stat-label" { "RTSP Ingest" }
                    span class=(rtsp_class) { (rtsp_label) }
                    span class="stat-sub" { (rtsp_sub) }
                }
            }

            (render_stream_health_section(config, &snap, probe, &media))
            (render_viewers_section(&snap))
        }
        @if include_oob {
            (live_pill(&snap, probe, true))
        }
    }
}

#[must_use]
pub fn render_status_page(config: &Config, probe: &IngestProbeReport) -> Html {
    let version = env!("CARGO_PKG_VERSION");
    let snap = config.metrics.snapshot();
    let base_url = format!("http://{}:{}", config.host_ip, config.http_port);
    let stream_path = format!("/auto/v{}", config.channel_number);
    let rtmp_ingest = format!("rtmp://{}:1935/live", config.host_ip);

    html! {
        (DOCTYPE)
        html lang="en" data-theme="dark" {
            head {
                meta charset="UTF-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0";
                title { (config.friendly_name) " · Status" }
                link rel="icon" type="image/png" href="/static/logo.png";
                link rel="stylesheet" href="/static/pico.min.css";
                link rel="stylesheet" href="/static/style.css";
                script src="/static/htmx.min.js" defer {}
            }
            body {
                main class="container" {
                    header class="page-header" {
                        h1 {
                            img src="/static/logo.png" alt="" class="brand-logo" width="32" height="32";
                            (config.friendly_name) " "
                            span class="badge" { "v" (version) }
                        }
                        (live_pill(&snap, probe, false))
                    }

                    (render_status_panel(config, probe, false))

                    article {
                        div class="card-head" { h2 { "Tuner Configuration" } }
                        dl class="kv-list" {
                            div class="kv" {
                                dt { "Channel" }
                                dd { "v" (config.channel_number) " · " (config.friendly_name) }
                            }
                            div class="kv" {
                                dt { "Host Address" }
                                dd { code { (config.host_ip) ":" (config.http_port) } }
                            }
                            div class="kv" {
                                dt { "OBS RTMP Ingest" }
                                dd { code { (rtmp_ingest) } " (key: " code { "stream" } ")" }
                            }
                            div class="kv" {
                                dt { "Audio Pipeline" }
                                dd { (config.audio_codec) " · " (config.audio_bitrate) }
                            }
                            div class="kv" {
                                dt { "Buffer Safety" }
                                dd { (format!("{:.1}s", config.buffer_sec)) " (muxdelay " (config.half_buffer) "s)" }
                            }
                            div class="kv" {
                                dt { "Reconnect Grace" }
                                dd { (format!("{:.1}s", config.reconnect_grace.as_secs_f64())) }
                            }
                            div class="kv" {
                                dt { "Device UUID" }
                                dd { code { (config.device_uuid) } }
                            }
                        }
                    }

                    article {
                        div class="card-head" { h2 { "Endpoints & Diagnostics" } }
                        div class="endpoints" {
                            a class="endpoint" href=(stream_path) {
                                strong { "MPEG-TS Channel Stream" }
                                span { (base_url) (stream_path) }
                            }
                            a class="endpoint" href="/api/status" target="_blank" rel="noopener" {
                                strong { "Live Diagnostics JSON" }
                                span { "/api/status" }
                            }
                            a class="endpoint" href="/discover.json" target="_blank" rel="noopener" {
                                strong { "HDHomeRun Discover" }
                                span { "/discover.json" }
                            }
                            a class="endpoint" href="/lineup.json" target="_blank" rel="noopener" {
                                strong { "Channel Lineup" }
                                span { "/lineup.json" }
                            }
                            a class="endpoint" href="/dms/device.xml" target="_blank" rel="noopener" {
                                strong { "DLNA / UPnP Device XML" }
                                span { "/dms/device.xml" }
                            }
                        }
                    }

                    p class="footer-note" {
                        "OBS HomeRun · Rust + Axum + Maud + HTMX"
                    }
                }
            }
        }
    }
}

pub async fn handle_index(State(config): State<Arc<Config>>) -> AxumHtml<String> {
    let probe = config.probe_ingest().await;
    AxumHtml(render_status_page(&config, &probe).into_string())
}

pub async fn handle_status_partial(State(config): State<Arc<Config>>) -> AxumHtml<String> {
    let probe = config.probe_ingest().await;
    AxumHtml(render_status_panel(&config, &probe, true).into_string())
}
