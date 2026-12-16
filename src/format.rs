use std::time::Duration;

#[must_use]
pub fn truncate_str(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Format a duration into a compact human-readable uptime string.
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

/// Map a raw HTTP `User-Agent` header into a compact, readable client label.
#[must_use]
pub fn classify_user_agent(ua: Option<&str>) -> String {
    let Some(raw) = ua.map(str::trim).filter(|s| !s.is_empty()) else {
        return "DLNA / TV Client".to_string();
    };
    let lower = raw.to_ascii_lowercase();
    let known: &[(&str, &str)] = &[
        ("tizen", "Samsung Tizen TV"),
        ("samsung", "Samsung Smart TV"),
        ("web0s", "LG webOS TV"),
        ("webos", "LG webOS TV"),
        ("lg netcast", "LG Smart TV"),
        ("bravia", "Sony Bravia TV"),
        ("roku", "Roku Media Player"),
        ("plex", "Plex Live TV"),
        ("jellyfin", "Jellyfin"),
        ("kodi", "Kodi PVR"),
        ("channels", "Channels DVR"),
        ("vlc", "VLC Media Player"),
        ("lavf", "FFmpeg / Lavf"),
        ("mpv", "mpv Player"),
        ("curl", "curl"),
    ];
    for &(needle, label) in known {
        if lower.contains(needle) {
            return label.to_string();
        }
    }
    truncate_str(raw, 36)
}

/// Format a bits-per-second throughput reading into a human-friendly bitrate string.
#[must_use]
pub fn format_bitrate(bps: u64) -> String {
    if bps == 0 {
        return "0 bps".to_string();
    }
    #[allow(clippy::cast_precision_loss)]
    if bps >= 1_000_000 {
        format!("{:.2} Mbps", (bps as f64) / 1_000_000.0)
    } else if bps >= 1_000 {
        format!("{:.0} Kbps", (bps as f64) / 1_000.0)
    } else {
        format!("{bps} bps")
    }
}

/// Format a byte counter into a human-friendly size string.
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    #[allow(clippy::cast_precision_loss)]
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
