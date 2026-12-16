pub use crate::metrics::{MediaMtxState, RuntimeMetrics, ViewerGuard};
use crate::probe::{IngestProbeReport, ProbeCache};
use md5::{Digest, Md5};
use std::net::UdpSocket;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};

const DEFAULT_RECONNECT_GRACE_SEC: f64 = 10.0;
const DEFAULT_READ_STALL_SEC: f64 = 8.0;
const DEFAULT_WRITE_STALL_SEC: f64 = 15.0;
const DEFAULT_INITIAL_READ_SEC: f64 = 8.0;
const DEFAULT_MAX_VIEWERS: usize = 8;

/// Escape XML special characters (`&`, `<`, `>`, `"`, `'`) for safe XML interpolation.
#[must_use]
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct Config {
    pub friendly_name: String,
    pub channel_number: String,
    pub host_ip: String,
    pub http_port: u16,
    pub rtsp_source: String,
    pub ffmpeg_bin: String,
    pub buffer_sec: f64,
    pub half_buffer: String,
    pub audio_codec: String,
    pub audio_bitrate: String,
    pub device_uuid: String,
    pub max_viewers: usize,
    pub reconnect_grace: Duration,
    pub read_stall_timeout: Duration,
    pub write_stall_timeout: Duration,
    pub initial_read_timeout: Duration,
    pub metrics: Arc<RuntimeMetrics>,
    viewer_semaphore: Arc<Semaphore>,
    probe_cache: Arc<ProbeCache>,
    shutdown_tx: watch::Sender<bool>,
}

#[must_use]
pub fn get_default_host_ip() -> String {
    if let Ok(env) = std::env::var("HOST_IP") {
        let trimmed = env.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(local_addr) = socket.local_addr() {
                return local_addr.ip().to_string();
            }
        }
    }

    "127.0.0.1".to_string()
}

#[must_use]
pub fn generate_uuid(name: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("obs-homerun.{name}").as_bytes());
    let mut h = hasher.finalize();

    // RFC 4122 version 3 and variant
    h[6] = (h[6] & 0x0f) | 0x30;
    h[8] = (h[8] & 0x3f) | 0x80;

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]
    )
}

fn parse_env_duration(name: &str, default_secs: f64, min_secs: f64) -> Duration {
    let secs = std::env::var(name)
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= min_secs)
        .unwrap_or(default_secs);
    Duration::from_secs_f64(secs)
}

impl Config {
    #[must_use]
    pub fn from_env() -> Self {
        let friendly_name =
            std::env::var("FRIENDLY_NAME").unwrap_or_else(|_| "OBS HomeRun".to_string());
        let channel_number = std::env::var("CHANNEL_NUMBER").unwrap_or_else(|_| "1.1".to_string());
        let http_port = std::env::var("HTTP_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(5004);
        let host_ip = get_default_host_ip();
        let rtsp_source = std::env::var("RTSP_SOURCE")
            .unwrap_or_else(|_| "rtsp://127.0.0.1:8554/live/stream".to_string());
        let ffmpeg_bin = std::env::var("FFMPEG_BIN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "ffmpeg".to_string());

        let buffer_sec = std::env::var("BUFFER_SECONDS")
            .ok()
            .and_then(|b| b.parse::<f64>().ok())
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(3.0);
        let half = (buffer_sec / 2.0).max(0.5);
        let half_buffer = format!("{half:.1}");

        let audio_codec = std::env::var("AUDIO_CODEC").unwrap_or_else(|_| "ac3".to_string());
        let audio_bitrate = std::env::var("AUDIO_BITRATE").unwrap_or_else(|_| "384k".to_string());

        let device_uuid =
            std::env::var("DEVICE_UUID").unwrap_or_else(|_| generate_uuid(&friendly_name));

        let max_viewers = std::env::var("MAX_VIEWERS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&v| v >= 1)
            .unwrap_or(DEFAULT_MAX_VIEWERS);

        let reconnect_grace =
            parse_env_duration("RECONNECT_GRACE_SECONDS", DEFAULT_RECONNECT_GRACE_SEC, 0.0);
        let read_stall_timeout =
            parse_env_duration("STREAM_READ_TIMEOUT_SECONDS", DEFAULT_READ_STALL_SEC, 0.5);
        let write_stall_timeout =
            parse_env_duration("STREAM_WRITE_TIMEOUT_SECONDS", DEFAULT_WRITE_STALL_SEC, 0.5);
        let initial_read_timeout = Duration::from_secs_f64(DEFAULT_INITIAL_READ_SEC);
        let (shutdown_tx, _) = watch::channel(false);

        Self {
            friendly_name,
            channel_number,
            host_ip,
            http_port,
            rtsp_source,
            ffmpeg_bin,
            buffer_sec,
            half_buffer,
            audio_codec,
            audio_bitrate,
            device_uuid,
            max_viewers,
            reconnect_grace,
            read_stall_timeout,
            write_stall_timeout,
            initial_read_timeout,
            metrics: Arc::new(RuntimeMetrics::new()),
            viewer_semaphore: Arc::new(Semaphore::new(max_viewers)),
            probe_cache: Arc::new(ProbeCache::default()),
            shutdown_tx,
        }
    }

    /// Attempt to reserve a concurrent viewer slot without blocking.
    #[must_use]
    pub fn try_acquire_viewer_slot(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.viewer_semaphore).try_acquire_owned().ok()
    }

    /// Update the maximum concurrent viewer limit and reset the concurrency semaphore.
    pub fn set_max_viewers(&mut self, max_viewers: usize) {
        self.max_viewers = max_viewers.max(1);
        self.viewer_semaphore = Arc::new(Semaphore::new(self.max_viewers));
    }

    /// Probe the configured RTSP ingest using the short-TTL singleflight cache.
    pub async fn probe_ingest(&self) -> IngestProbeReport {
        self.probe_cache.probe(&self.rtsp_source).await
    }

    #[must_use]
    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    pub fn trigger_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    #[must_use]
    pub fn device_xml(&self) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0" xmlns:dlna="urn:schemas-dlna-org:device-1-0">
  <specVersion>
    <major>1</major>
    <minor>0</minor>
  </specVersion>
  <device>
    <dlna:X_DLNADOC>DMS-1.50</dlna:X_DLNADOC>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>{name}</friendlyName>
    <presentationURL>/</presentationURL>
    <manufacturer>OBS HomeRun</manufacturer>
    <manufacturerURL>https://github.com/bradwestness/obs-homerun</manufacturerURL>
    <modelDescription>{name} Virtual HDTV Tuner</modelDescription>
    <modelName>OBS HomeRun</modelName>
    <modelNumber>HDTV-1.0</modelNumber>
    <modelURL>https://github.com/bradwestness/obs-homerun</modelURL>
    <serialNumber>107BDESK</serialNumber>
    <UDN>uuid:{uuid}</UDN>
    <iconList>
      <icon>
        <mimetype>image/png</mimetype>
        <width>512</width>
        <height>512</height>
        <depth>32</depth>
        <url>/static/logo.png</url>
      </icon>
    </iconList>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ConnectionManager</serviceId>
        <SCPDURL>/dms/ConnectionManager.xml</SCPDURL>
        <controlURL>http://{host}:{port}/dms/ConnectionManager</controlURL>
        <eventSubURL>http://{host}:{port}/dms/ConnectionManager</eventSubURL>
      </service>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>
        <SCPDURL>/dms/ContentDirectory.xml</SCPDURL>
        <controlURL>http://{host}:{port}/dms/ContentDirectory</controlURL>
        <eventSubURL>http://{host}:{port}/dms/ContentDirectory</eventSubURL>
      </service>
    </serviceList>
  </device>
</root>"#,
            name = escape_xml(&self.friendly_name),
            uuid = escape_xml(&self.device_uuid),
            host = escape_xml(&self.host_ip),
            port = self.http_port
        )
    }

    #[must_use]
    pub fn discover_json(&self) -> String {
        serde_json::json!({
            "FriendlyName": self.friendly_name,
            "ModelNumber": "HDTV-1.0",
            "FirmwareName": "v_atsc_tuner",
            "FirmwareVersion": "20260101",
            "DeviceID": "107BDESK",
            "DeviceAuth": "desktop",
            "BaseURL": format!("http://{}:{}", self.host_ip, self.http_port),
            "LineupURL": format!("http://{}:{}/lineup.json", self.host_ip, self.http_port),
            "TunerCount": 2
        })
        .to_string()
    }

    #[must_use]
    pub fn lineup_json(&self) -> String {
        serde_json::json!([
            {
                "GuideNumber": self.channel_number,
                "GuideName": self.friendly_name,
                "URL": format!("http://{}:{}/auto/v{}", self.host_ip, self.http_port, self.channel_number)
            }
        ])
        .to_string()
    }

    fn raw_didl_item_xml(&self) -> String {
        format!(
            "<item id=\"v1\" parentID=\"0\" restricted=\"1\"><dc:title>{name}</dc:title><upnp:class>object.item.videoItem.videoBroadcast</upnp:class><upnp:channelNr>{ch}</upnp:channelNr><upnp:channelName>{name}</upnp:channelName><res protocolInfo=\"http-get:*:video/mpeg:DLNA.ORG_PN=AVC_TS_HD_60_AC3_ISO;DLNA.ORG_OP=00;DLNA.ORG_FLAGS=01700000000000000000000000000000\">http://{host}:{port}/auto/v{ch}</res><res protocolInfo=\"http-get:*:video/mp2t:*\">http://{host}:{port}/auto/v{ch}</res><res protocolInfo=\"http-get:*:video/vnd.dlna.mpeg-tts:DLNA.ORG_PN=AVC_TS_NA_ISO;DLNA.ORG_OP=00;DLNA.ORG_FLAGS=01700000000000000000000000000000\">http://{host}:{port}/auto/v{ch}</res></item>",
            name = escape_xml(&self.friendly_name),
            ch = escape_xml(&self.channel_number),
            host = escape_xml(&self.host_ip),
            port = self.http_port
        )
    }

    #[must_use]
    pub fn didl_item(&self) -> String {
        let raw = format!(
            "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\">{item}</DIDL-Lite>",
            item = self.raw_didl_item_xml()
        );
        escape_xml(&raw)
    }

    #[must_use]
    pub fn didl_containers(&self) -> String {
        let raw = format!(
            "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\"><container id=\"Channels\" parentID=\"0\" restricted=\"1\"><dc:title>Channels</dc:title><upnp:class>object.container</upnp:class><dlna:containerType>Tuner_1_0</dlna:containerType></container>{item}</DIDL-Lite>",
            item = self.raw_didl_item_xml()
        );
        escape_xml(&raw)
    }
}
