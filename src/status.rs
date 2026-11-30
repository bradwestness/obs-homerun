use crate::config::{Config, MediaMtxState};
use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse},
};
use maud::{html, Markup, DOCTYPE};
use std::sync::Arc;
use std::time::Duration;

const HTMX_JS: &str = include_str!("assets/htmx.min.js");
const PICO_CSS: &str = include_str!("assets/pico.min.css");
const STYLE_CSS: &str = include_str!("assets/style.css");
const LOGO_PNG: &[u8] = include_bytes!("assets/logo.png");

/// Extract `host:port` from an RTSP URL (defaulting to port `554`).
#[must_use]
pub fn parse_rtsp_host_port(url: &str) -> Option<String> {
    let without_scheme = url
        .strip_prefix("rtsp://")
        .or_else(|| url.strip_prefix("rtsps://"))?;
    let authority = without_scheme.split('/').next()?;
    let host_port = authority.rsplit('@').next()?;
    if host_port.is_empty() {
        return None;
    }

    if host_port.starts_with('[') {
        if host_port.contains("]:") {
            Some(host_port.to_string())
        } else {
            Some(format!("{host_port}:554"))
        }
    } else if host_port.contains(':') {
        Some(host_port.to_string())
    } else {
        Some(format!("{host_port}:554"))
    }
}

/// Fast non-blocking TCP reachability probe for the configured RTSP ingest.
pub async fn probe_rtsp_reachable(url: &str) -> bool {
    let Some(addr) = parse_rtsp_host_port(url) else {
        return false;
    };
    matches!(
        tokio::time::timeout(
            Duration::from_millis(250),
            tokio::net::TcpStream::connect(addr),
        )
        .await,
        Ok(Ok(_))
    )
}

#[must_use]
pub fn format_uptime(dur: Duration) -> String {
    let total_secs = dur.as_secs();
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;

    if days > 0 {
        format!("{days}d {hours:02}h {mins:02}m {secs:02}s")
    } else if hours > 0 {
        format!("{hours}h {mins:02}m {secs:02}s")
    } else if mins > 0 {
        format!("{mins}m {secs:02}s")
    } else {
        format!("{secs}s")
    }
}

fn live_pill(viewers: usize, rtsp_reachable: bool, oob: bool) -> Markup {
    let (class, text) = if viewers > 0 {
        let noun = if viewers == 1 { "viewer" } else { "viewers" };
        ("pill ok", format!("LIVE · {viewers} {noun}"))
    } else if rtsp_reachable {
        ("pill ok", "READY · Standby".to_string())
    } else {
        ("pill warn", "WAITING · RTSP Offline".to_string())
    };

    html! {
        span id="live-pill" class=(class) hx-swap-oob=[oob.then_some("true")] {
            (text)
        }
    }
}

#[must_use]
pub fn render_status_panel(config: &Config, rtsp_reachable: bool, include_oob: bool) -> Markup {
    let viewers = config.metrics.active_viewers();
    let total = config.metrics.total_connections();
    let uptime = format_uptime(config.metrics.uptime());
    let mtx = config.metrics.mediamtx_state();

    let (mtx_class, mtx_sub) = match mtx {
        MediaMtxState::EmbeddedRunning => ("stat-val ok-text", "Managed supervisor"),
        MediaMtxState::EmbeddedRestarting => ("stat-val warn-text", "Restarting engine"),
        MediaMtxState::External => ("stat-val", "External service"),
    };

    let (rtsp_class, rtsp_label) = if rtsp_reachable {
        ("stat-val ok-text", "Reachable")
    } else {
        ("stat-val warn-text", "Unreachable")
    };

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
                    span class="stat-val" { (viewers) }
                    span class="stat-sub" { (total) " total since boot" }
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
                    span class="stat-sub" { (config.rtsp_source) }
                }
            }
        }
        @if include_oob {
            (live_pill(viewers, rtsp_reachable, true))
        }
    }
}

#[must_use]
pub fn render_status_page(config: &Config, rtsp_reachable: bool) -> Markup {
    let version = env!("CARGO_PKG_VERSION");
    let viewers = config.metrics.active_viewers();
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
                        (live_pill(viewers, rtsp_reachable, false))
                    }

                    (render_status_panel(config, rtsp_reachable, false))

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

pub async fn handle_index(State(config): State<Arc<Config>>) -> Html<String> {
    let rtsp_reachable = probe_rtsp_reachable(&config.rtsp_source).await;
    Html(render_status_page(&config, rtsp_reachable).into_string())
}

pub async fn handle_status_partial(State(config): State<Arc<Config>>) -> Html<String> {
    let rtsp_reachable = probe_rtsp_reachable(&config.rtsp_source).await;
    Html(render_status_panel(&config, rtsp_reachable, true).into_string())
}

pub async fn handle_htmx_js() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/javascript; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=3600"),
            ),
        ],
        HTMX_JS,
    )
}

pub async fn handle_pico_css() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/css; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=3600"),
            ),
        ],
        PICO_CSS,
    )
}

pub async fn handle_style_css() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/css; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=3600"),
            ),
        ],
        STYLE_CSS,
    )
}

pub async fn handle_logo_png() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        LOGO_PNG,
    )
}
