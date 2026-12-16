use crate::metrics::StreamMediaInfo;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TCP_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const RTSP_READ_TIMEOUT: Duration = Duration::from_millis(300);
const MAX_RTSP_RESPONSE_BYTES: usize = 8192;
const PROBE_CACHE_TTL: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestProbeStatus {
    /// TCP connection to the RTSP server failed or timed out.
    Offline,
    /// RTSP server is reachable, but no active OBS publisher is streaming on the path.
    Standby,
    /// RTSP `DESCRIBE` returned `200 OK` with active media tracks.
    Live(StreamMediaInfo),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestProbeReport {
    pub tcp_reachable: bool,
    pub status: IngestProbeStatus,
    pub latency_ms: Option<u64>,
}

fn strip_rtsp_scheme(url: &str) -> Option<(&'static str, &str)> {
    let bytes = url.as_bytes();
    if bytes
        .get(..8)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"rtsps://"))
    {
        Some(("rtsps://", &url[8..]))
    } else if bytes
        .get(..7)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"rtsp://"))
    {
        Some(("rtsp://", &url[7..]))
    } else {
        None
    }
}

/// Extract `host:port` from an RTSP URL (defaulting to port `554`).
#[must_use]
pub fn parse_rtsp_host_port(url: &str) -> Option<String> {
    let (_, without_scheme) = strip_rtsp_scheme(url)?;
    let authority = without_scheme.split(['/', '?', '#']).next()?;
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

/// Strip any embedded `user:pass@` credentials from an RTSP URL for safe request lines and UI display.
#[must_use]
pub fn sanitize_rtsp_url(url: &str) -> String {
    let Some((scheme, rest)) = strip_rtsp_scheme(url) else {
        return url.to_string();
    };

    let (authority, suffix) = rest
        .find(['/', '?', '#'])
        .map_or((rest, ""), |idx| rest.split_at(idx));
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    format!("{scheme}{host_port}{suffix}")
}

fn find_rtsp_scheme_offset(text: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes
            .get(i..i + 8)
            .is_some_and(|b| b.eq_ignore_ascii_case(b"rtsps://"))
        {
            return Some((i, 8));
        }
        if bytes
            .get(i..i + 7)
            .is_some_and(|b| b.eq_ignore_ascii_case(b"rtsp://"))
        {
            return Some((i, 7));
        }
        i += 1;
    }
    None
}

/// Redact any embedded `user:pass@` credentials from `rtsp://` or `rtsps://` URLs
/// appearing anywhere inside log or error text.
#[must_use]
pub fn redact_rtsp_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;

    while let Some((start, scheme_len)) = find_rtsp_scheme_offset(text, cursor) {
        out.push_str(&text[cursor..start]);
        let after_scheme = start + scheme_len;
        let rel_end = text[after_scheme..]
            .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '<' | '>'))
            .unwrap_or(text.len() - after_scheme);
        let end = after_scheme + rel_end;
        out.push_str(&sanitize_rtsp_url(&text[start..end]));
        cursor = end;
    }

    out.push_str(&text[cursor..]);
    out
}

/// Short-TTL, singleflight-coalescing cache for outbound RTSP ingest probes.
#[derive(Debug)]
pub struct ProbeCache {
    ttl: Duration,
    state: tokio::sync::Mutex<Option<(Instant, String, IngestProbeReport)>>,
}

impl Default for ProbeCache {
    fn default() -> Self {
        Self::new(PROBE_CACHE_TTL)
    }
}

impl ProbeCache {
    #[must_use]
    pub const fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            state: tokio::sync::Mutex::const_new(None),
        }
    }

    /// Probe the RTSP ingest while coalescing concurrent callers and reusing fresh results
    /// for the configured TTL.
    pub async fn probe(&self, url: &str) -> IngestProbeReport {
        let mut guard = self.state.lock().await;
        if let Some((fetched_at, ref cached_url, ref report)) = *guard {
            if cached_url == url && fetched_at.elapsed() < self.ttl {
                return report.clone();
            }
        }
        let report = probe_rtsp_ingest(url).await;
        *guard = Some((Instant::now(), url.to_string(), report.clone()));
        report
    }
}

/// Fast non-blocking TCP reachability probe for the configured RTSP ingest.
pub async fn probe_rtsp_reachable(url: &str) -> bool {
    let Some(addr) = parse_rtsp_host_port(url) else {
        return false;
    };
    matches!(
        tokio::time::timeout(TCP_CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr)).await,
        Ok(Ok(_))
    )
}

/// Non-blocking RTSP `DESCRIBE` probe that detects whether an OBS feed is actively publishing
/// and parses SDP video/audio codec metadata without spawning `FFmpeg`.
pub async fn probe_rtsp_ingest(url: &str) -> IngestProbeReport {
    let Some(addr) = parse_rtsp_host_port(url) else {
        return IngestProbeReport {
            tcp_reachable: false,
            status: IngestProbeStatus::Offline,
            latency_ms: None,
        };
    };

    let started = Instant::now();
    let Ok(Ok(mut stream)) =
        tokio::time::timeout(TCP_CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr)).await
    else {
        return IngestProbeReport {
            tcp_reachable: false,
            status: IngestProbeStatus::Offline,
            latency_ms: None,
        };
    };

    #[allow(clippy::cast_possible_truncation)]
    let latency_ms = Some(started.elapsed().as_millis() as u64);

    // Do not attempt plaintext RTSP DESCRIBE over TLS URLs; report TCP standby instead.
    if matches!(strip_rtsp_scheme(url), Some(("rtsps://", _))) {
        return IngestProbeReport {
            tcp_reachable: true,
            status: IngestProbeStatus::Standby,
            latency_ms,
        };
    }

    let safe_url = sanitize_rtsp_url(url);
    let request = format!(
        "DESCRIBE {safe_url} RTSP/1.0\r\nCSeq: 1\r\nUser-Agent: OBS-HomeRun\r\nAccept: application/sdp\r\n\r\n"
    );

    if tokio::time::timeout(RTSP_READ_TIMEOUT, stream.write_all(request.as_bytes()))
        .await
        .is_err()
    {
        return IngestProbeReport {
            tcp_reachable: true,
            status: IngestProbeStatus::Standby,
            latency_ms,
        };
    }

    let response = read_rtsp_response(&mut stream).await;
    let status = parse_rtsp_describe_response(&response);
    IngestProbeReport {
        tcp_reachable: true,
        status,
        latency_ms,
    }
}

async fn read_rtsp_response(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + RTSP_READ_TIMEOUT;

    while buf.len() < MAX_RTSP_RESPONSE_BYTES {
        let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
            break;
        };
        let Ok(Ok(n)) = tokio::time::timeout(remaining, stream.read(&mut chunk)).await else {
            break;
        };
        if n == 0 {
            break;
        }
        let take = n.min(MAX_RTSP_RESPONSE_BYTES - buf.len());
        buf.extend_from_slice(&chunk[..take]);
        if has_complete_rtsp_response(&buf) {
            break;
        }
    }

    String::from_utf8_lossy(&buf).into_owned()
}

fn has_complete_rtsp_response(buf: &[u8]) -> bool {
    let text = String::from_utf8_lossy(buf);
    let Some((headers, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let content_len = headers.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("content-length") {
            v.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    content_len.is_none_or(|expected| body.len() >= expected)
}

/// Parse an RTSP `DESCRIBE` response and optional SDP payload into an [`IngestProbeStatus`].
#[must_use]
pub fn parse_rtsp_describe_response(response: &str) -> IngestProbeStatus {
    let Some(status_line) = response.lines().next() else {
        return IngestProbeStatus::Standby;
    };
    let status_code = status_line.split_whitespace().nth(1);
    if status_code != Some("200") {
        return IngestProbeStatus::Standby;
    }

    let body = response
        .split_once("\r\n\r\n")
        .or_else(|| response.split_once("\n\n"))
        .map_or("", |(_, b)| b);
    let media = parse_sdp_media(body);
    IngestProbeStatus::Live(media)
}

/// Extract video and audio track codecs from an SDP body returned by RTSP `DESCRIBE`.
#[must_use]
pub fn parse_sdp_media(sdp: &str) -> StreamMediaInfo {
    let mut info = StreamMediaInfo::default();
    let mut section = "";

    for raw_line in sdp.lines() {
        let line = raw_line.trim();
        if line.starts_with("m=video ") {
            section = "video";
        } else if line.starts_with("m=audio ") {
            section = "audio";
        } else if line.starts_with("m=") {
            section = "other";
        } else if let Some(rtpmap) = line.strip_prefix("a=rtpmap:") {
            apply_sdp_rtpmap(section, rtpmap, &mut info);
        } else if let Some(fps) = line.strip_prefix("a=framerate:") {
            if section == "video" && info.video_fps.is_none() && !fps.trim().is_empty() {
                info.video_fps = Some(format!("{} fps", fps.trim()));
            }
        }
    }

    info
}

fn apply_sdp_rtpmap(section: &str, rtpmap: &str, info: &mut StreamMediaInfo) {
    let Some(spec) = rtpmap.split_whitespace().nth(1) else {
        return;
    };
    let mut parts = spec.split('/');
    let Some(codec_raw) = parts.next() else {
        return;
    };
    let clock = parts.next();
    let channels = parts.next();

    match section {
        "video" if info.video_codec.is_none() => {
            info.video_codec = Some(normalize_codec_name(codec_raw));
        }
        "audio" if info.audio_codec.is_none() => {
            info.audio_codec = Some(normalize_codec_name(codec_raw));
            if let Some(hz_str) = clock {
                if let Ok(hz) = hz_str.parse::<u32>() {
                    info.audio_sample_rate = Some(format_sample_rate(hz));
                }
            }
            if let Some(ch_str) = channels {
                info.audio_channels = Some(match ch_str {
                    "1" => "mono".to_string(),
                    "2" => "stereo".to_string(),
                    "6" => "5.1".to_string(),
                    other => format!("{other} ch"),
                });
            }
        }
        _ => {}
    }
}

pub(crate) fn normalize_codec_name(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "h264" | "avc" => "H.264".to_string(),
        "hevc" | "h265" => "H.265 / HEVC".to_string(),
        "mpeg2video" => "MPEG-2".to_string(),
        "aac" | "mpeg4-generic" => "AAC".to_string(),
        "ac3" => "AC-3".to_string(),
        "eac3" => "E-AC-3".to_string(),
        "opus" => "Opus".to_string(),
        "mp2" => "MP2".to_string(),
        "mp3" => "MP3".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

fn format_sample_rate(hz: u32) -> String {
    if hz.is_multiple_of(1000) {
        format!("{} kHz", hz / 1000)
    } else {
        format!("{:.1} kHz", f64::from(hz) / 1000.0)
    }
}

fn extract_resolution(segment: &str) -> Option<String> {
    let token = segment.split_whitespace().next()?;
    let (w, h) = token.split_once('x')?;
    let w_num: u32 = w.parse().ok()?;
    let h_num: u32 = h.parse().ok()?;
    if (160..=7680).contains(&w_num) && (120..=4320).contains(&h_num) {
        Some(format!("{w_num}x{h_num}"))
    } else {
        None
    }
}

fn parse_video_stream_details(details: &str, media: &mut StreamMediaInfo) {
    let parts: Vec<&str> = details.split(',').map(str::trim).collect();
    if let Some(first) = parts.first() {
        if let Some(token) = first.split_whitespace().next() {
            if !token.is_empty() {
                media.video_codec = Some(normalize_codec_name(token));
            }
        }
    }
    for part in parts.iter().skip(1) {
        if media.video_resolution.is_none() {
            if let Some(res) = extract_resolution(part) {
                media.video_resolution = Some(res);
            }
        }
        if media.video_fps.is_none() && part.ends_with(" fps") {
            media.video_fps = Some((*part).to_string());
        }
    }
}

fn parse_audio_stream_details(details: &str, media: &mut StreamMediaInfo) {
    let parts: Vec<&str> = details.split(',').map(str::trim).collect();
    if let Some(first) = parts.first() {
        if let Some(token) = first.split_whitespace().next() {
            if !token.is_empty() {
                media.audio_codec = Some(normalize_codec_name(token));
            }
        }
    }
    for part in parts.iter().skip(1) {
        if let Some(hz_str) = part.strip_suffix(" Hz") {
            if let Ok(hz) = hz_str.trim().parse::<u32>() {
                media.audio_sample_rate = Some(format_sample_rate(hz));
            }
        } else if matches!(
            *part,
            "mono" | "stereo" | "2.1" | "5.1" | "5.1(side)" | "7.1"
        ) {
            media.audio_channels = Some((*part).to_string());
        }
    }
}

/// Parse an `FFmpeg` stderr line to update stream metadata and surface actionable error lines.
pub fn parse_ffmpeg_stderr_line(line: &str, media: &mut StreamMediaInfo) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Parse only input stream declarations (`Stream #0:...`) so output AC-3 lines do not overwrite input metadata.
    if trimmed.contains("Stream #0:") {
        if let Some((_, details)) = trimmed.split_once("Video:") {
            parse_video_stream_details(details.trim(), media);
            return None;
        }
        if let Some((_, details)) = trimmed.split_once("Audio:") {
            parse_audio_stream_details(details.trim(), media);
            return None;
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    let is_notable_error = lower.contains("connection refused")
        || lower.contains("404 not found")
        || lower.contains("timed out")
        || lower.contains("server returned")
        || lower.contains("invalid data found")
        || lower.contains("error opening input")
        || lower.contains("broken pipe");
    if is_notable_error {
        return Some(redact_rtsp_credentials(trimmed));
    }
    None
}
