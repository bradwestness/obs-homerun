use crate::format::truncate_str;
pub use crate::format::{classify_user_agent, format_bitrate, format_bytes};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{
    atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const BITRATE_WINDOW: Duration = Duration::from_secs(4);
const MAX_ERROR_LEN: usize = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MediaMtxState {
    External = 0,
    EmbeddedRunning = 1,
    EmbeddedRestarting = 2,
}

impl MediaMtxState {
    const fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::EmbeddedRunning,
            2 => Self::EmbeddedRestarting,
            _ => Self::External,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::External => "External",
            Self::EmbeddedRunning => "Embedded · Running",
            Self::EmbeddedRestarting => "Embedded · Restarting",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerState {
    Connecting,
    Streaming,
    Reconnecting(u32),
}

impl ViewerState {
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Connecting => "Connecting".to_string(),
            Self::Streaming => "Streaming".to_string(),
            Self::Reconnecting(attempt) => format!("Reconnecting (#{attempt})"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamMediaInfo {
    pub video_codec: Option<String>,
    pub video_resolution: Option<String>,
    pub video_fps: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_sample_rate: Option<String>,
    pub audio_channels: Option<String>,
}

impl StreamMediaInfo {
    #[must_use]
    pub const fn has_video(&self) -> bool {
        self.video_codec.is_some()
    }

    #[must_use]
    pub const fn has_audio(&self) -> bool {
        self.audio_codec.is_some()
    }

    #[must_use]
    pub fn video_summary(&self) -> String {
        let Some(ref codec) = self.video_codec else {
            return "None detected".to_string();
        };
        let mut parts = vec![codec.clone()];
        if let Some(ref res) = self.video_resolution {
            parts.push(res.clone());
        }
        if let Some(ref fps) = self.video_fps {
            parts.push(fps.clone());
        }
        parts.join(" · ")
    }

    #[must_use]
    pub fn audio_summary(&self) -> String {
        let Some(ref codec) = self.audio_codec else {
            return "None detected".to_string();
        };
        let mut parts = vec![codec.clone()];
        if let Some(ref rate) = self.audio_sample_rate {
            parts.push(rate.clone());
        }
        if let Some(ref ch) = self.audio_channels {
            parts.push(ch.clone());
        }
        parts.join(" · ")
    }

    /// Merge missing fields from a fallback source (e.g. RTSP SDP probe).
    #[must_use]
    pub fn merged_with(&self, fallback: &Self) -> Self {
        Self {
            video_codec: self
                .video_codec
                .clone()
                .or_else(|| fallback.video_codec.clone()),
            video_resolution: self
                .video_resolution
                .clone()
                .or_else(|| fallback.video_resolution.clone()),
            video_fps: self
                .video_fps
                .clone()
                .or_else(|| fallback.video_fps.clone()),
            audio_codec: self
                .audio_codec
                .clone()
                .or_else(|| fallback.audio_codec.clone()),
            audio_sample_rate: self
                .audio_sample_rate
                .clone()
                .or_else(|| fallback.audio_sample_rate.clone()),
            audio_channels: self
                .audio_channels
                .clone()
                .or_else(|| fallback.audio_channels.clone()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ViewerSessionSnapshot {
    pub id: u64,
    pub client_addr: String,
    pub client_label: String,
    pub path: String,
    pub state: ViewerState,
    pub connected_for: Duration,
    pub bytes_sent: u64,
    pub bitrate_bps: u64,
    pub reconnects: u32,
}

#[derive(Clone, Debug)]
pub struct DiagnosticsSnapshot {
    pub active_viewers: usize,
    pub total_connections: u64,
    pub total_bytes_streamed: u64,
    pub aggregate_bitrate_bps: u64,
    pub peak_bitrate_bps: u64,
    pub total_reconnect_attempts: u64,
    pub total_reconnect_successes: u64,
    pub media: StreamMediaInfo,
    pub last_error: Option<String>,
    pub last_error_age: Option<Duration>,
    pub last_packet_age: Option<Duration>,
    pub viewers: Vec<ViewerSessionSnapshot>,
}

#[derive(Debug, Default)]
struct BitrateWindow {
    samples: VecDeque<(Instant, u64)>,
}

impl BitrateWindow {
    fn prune(&mut self, now: Instant) {
        while let Some(&(ts, _)) = self.samples.front() {
            if now.saturating_duration_since(ts) > BITRATE_WINDOW {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    fn record(&mut self, bytes: u64, now: Instant) {
        self.prune(now);
        if let Some((last_ts, last_bytes)) = self.samples.back_mut() {
            if now.saturating_duration_since(*last_ts) < Duration::from_millis(200) {
                *last_bytes = last_bytes.saturating_add(bytes);
                return;
            }
        }
        self.samples.push_back((now, bytes));
    }

    fn bitrate_bps(&mut self, now: Instant) -> u64 {
        self.prune(now);
        let Some(&(oldest, _)) = self.samples.front() else {
            return 0;
        };
        let total_bytes: u64 = self.samples.iter().map(|&(_, b)| b).sum();
        if total_bytes == 0 {
            return 0;
        }
        let span_secs = now.saturating_duration_since(oldest).as_secs_f64().max(1.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let bps = ((total_bytes as f64) * 8.0 / span_secs).round() as u64;
        bps
    }
}

#[derive(Debug)]
struct ViewerRecord {
    client_addr: String,
    client_label: String,
    path: String,
    state: ViewerState,
    connected_at: Instant,
    bytes_sent: u64,
    reconnects: u32,
    bitrate: BitrateWindow,
}

#[derive(Debug, Default)]
struct MetricsInner {
    viewers: BTreeMap<u64, ViewerRecord>,
    media: StreamMediaInfo,
    last_error: Option<(String, Instant)>,
    last_packet_at: Option<Instant>,
}

#[derive(Debug)]
pub struct RuntimeMetrics {
    started_at: Instant,
    next_viewer_id: AtomicU64,
    active_viewers: AtomicUsize,
    total_connections: AtomicU64,
    total_bytes_streamed: AtomicU64,
    total_reconnect_attempts: AtomicU64,
    total_reconnect_successes: AtomicU64,
    peak_bitrate_bps: AtomicU64,
    mediamtx_state: AtomicU8,
    inner: Mutex<MetricsInner>,
}

impl Default for RuntimeMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeMetrics {
    #[must_use]
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            next_viewer_id: AtomicU64::new(1),
            active_viewers: AtomicUsize::new(0),
            total_connections: AtomicU64::new(0),
            total_bytes_streamed: AtomicU64::new(0),
            total_reconnect_attempts: AtomicU64::new(0),
            total_reconnect_successes: AtomicU64::new(0),
            peak_bitrate_bps: AtomicU64::new(0),
            mediamtx_state: AtomicU8::new(MediaMtxState::External as u8),
            inner: Mutex::new(MetricsInner::default()),
        }
    }

    #[must_use]
    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    #[must_use]
    pub fn active_viewers(&self) -> usize {
        self.active_viewers.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn total_connections(&self) -> u64 {
        self.total_connections.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn total_bytes_streamed(&self) -> u64 {
        self.total_bytes_streamed.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn mediamtx_state(&self) -> MediaMtxState {
        MediaMtxState::from_u8(self.mediamtx_state.load(Ordering::Relaxed))
    }

    pub fn set_mediamtx_state(&self, state: MediaMtxState) {
        self.mediamtx_state.store(state as u8, Ordering::Relaxed);
    }

    #[must_use]
    pub fn track_viewer(self: &Arc<Self>) -> ViewerGuard {
        self.track_viewer_session("local".to_string(), None, "/auto/v1.1".to_string())
    }

    #[must_use]
    pub fn track_viewer_session(
        self: &Arc<Self>,
        client_addr: String,
        user_agent: Option<&str>,
        path: String,
    ) -> ViewerGuard {
        let id = self.next_viewer_id.fetch_add(1, Ordering::Relaxed);
        self.active_viewers.fetch_add(1, Ordering::Relaxed);
        self.total_connections.fetch_add(1, Ordering::Relaxed);

        let record = ViewerRecord {
            client_addr,
            client_label: classify_user_agent(user_agent),
            path,
            state: ViewerState::Connecting,
            connected_at: Instant::now(),
            bytes_sent: 0,
            reconnects: 0,
            bitrate: BitrateWindow::default(),
        };

        if let Ok(mut guard) = self.inner.lock() {
            guard.viewers.insert(id, record);
        }

        ViewerGuard {
            id,
            metrics: Arc::clone(self),
        }
    }

    pub fn record_error(&self, message: impl Into<String>) {
        let redacted = crate::probe::redact_rtsp_credentials(&message.into());
        let truncated = truncate_str(&redacted, MAX_ERROR_LEN);
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_error = Some((truncated, Instant::now()));
        }
    }

    pub fn observe_ffmpeg_stderr_line(&self, line: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(err) = crate::probe::parse_ffmpeg_stderr_line(line, &mut guard.media) {
                guard.last_error = Some((truncate_str(&err, MAX_ERROR_LEN), Instant::now()));
            }
        }
    }

    pub fn set_media_info(&self, media: StreamMediaInfo) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.media = media;
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> DiagnosticsSnapshot {
        let now = Instant::now();
        let mut viewers = Vec::new();
        let mut aggregate_bitrate_bps: u64 = 0;
        let mut media = StreamMediaInfo::default();
        let mut last_error = None;
        let mut last_error_age = None;
        let mut last_packet_age = None;

        if let Ok(mut guard) = self.inner.lock() {
            for (&id, rec) in &mut guard.viewers {
                let bitrate_bps = rec.bitrate.bitrate_bps(now);
                aggregate_bitrate_bps = aggregate_bitrate_bps.saturating_add(bitrate_bps);
                viewers.push(ViewerSessionSnapshot {
                    id,
                    client_addr: rec.client_addr.clone(),
                    client_label: rec.client_label.clone(),
                    path: rec.path.clone(),
                    state: rec.state,
                    connected_for: now.saturating_duration_since(rec.connected_at),
                    bytes_sent: rec.bytes_sent,
                    bitrate_bps,
                    reconnects: rec.reconnects,
                });
            }
            media = guard.media.clone();
            if let Some((ref msg, ts)) = guard.last_error {
                last_error = Some(msg.clone());
                last_error_age = Some(now.saturating_duration_since(ts));
            }
            if let Some(ts) = guard.last_packet_at {
                last_packet_age = Some(now.saturating_duration_since(ts));
            }
        }

        let peak = self
            .peak_bitrate_bps
            .fetch_max(aggregate_bitrate_bps, Ordering::Relaxed)
            .max(aggregate_bitrate_bps);

        DiagnosticsSnapshot {
            active_viewers: self.active_viewers(),
            total_connections: self.total_connections(),
            total_bytes_streamed: self.total_bytes_streamed(),
            aggregate_bitrate_bps,
            peak_bitrate_bps: peak,
            total_reconnect_attempts: self.total_reconnect_attempts.load(Ordering::Relaxed),
            total_reconnect_successes: self.total_reconnect_successes.load(Ordering::Relaxed),
            media,
            last_error,
            last_error_age,
            last_packet_age,
            viewers,
        }
    }
}

#[derive(Debug)]
pub struct ViewerGuard {
    id: u64,
    metrics: Arc<RuntimeMetrics>,
}

impl ViewerGuard {
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    pub fn set_state(&self, state: ViewerState) {
        if let Ok(mut guard) = self.metrics.inner.lock() {
            if let Some(rec) = guard.viewers.get_mut(&self.id) {
                rec.state = state;
            }
        }
    }

    pub fn record_bytes(&self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let now = Instant::now();
        self.metrics
            .total_bytes_streamed
            .fetch_add(bytes, Ordering::Relaxed);
        let mut agg: u64 = 0;
        if let Ok(mut guard) = self.metrics.inner.lock() {
            guard.last_packet_at = Some(now);
            if let Some(rec) = guard.viewers.get_mut(&self.id) {
                rec.bytes_sent = rec.bytes_sent.saturating_add(bytes);
                rec.bitrate.record(bytes, now);
            }
            for rec in guard.viewers.values_mut() {
                agg = agg.saturating_add(rec.bitrate.bitrate_bps(now));
            }
        }
        self.metrics
            .peak_bitrate_bps
            .fetch_max(agg, Ordering::Relaxed);
    }

    pub fn record_reconnect_attempt(&self, attempt: u32) {
        self.metrics
            .total_reconnect_attempts
            .fetch_add(1, Ordering::Relaxed);
        self.set_state(ViewerState::Reconnecting(attempt));
    }

    pub fn record_reconnect_success(&self) {
        self.metrics
            .total_reconnect_successes
            .fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.metrics.inner.lock() {
            if let Some(rec) = guard.viewers.get_mut(&self.id) {
                rec.reconnects = rec.reconnects.saturating_add(1);
                rec.state = ViewerState::Streaming;
            }
        }
    }
}

impl Drop for ViewerGuard {
    fn drop(&mut self) {
        self.metrics.active_viewers.fetch_sub(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.metrics.inner.lock() {
            guard.viewers.remove(&self.id);
        }
    }
}
