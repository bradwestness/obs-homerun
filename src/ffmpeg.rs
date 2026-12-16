use crate::config::Config;
use crate::metrics::RuntimeMetrics;
use crate::probe::redact_rtsp_credentials;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, ChildStderr, ChildStdout};
use tokio::sync::watch;
use tracing::{debug, warn};

pub(crate) const STREAM_CHUNK_BYTES: usize = 65_536;
const REAP_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_STDERR_LINE_BYTES: usize = 4096;
const STDERR_READ_CHUNK_BYTES: usize = 1024;

pub(crate) struct FfmpegSession {
    child: Child,
    pub(crate) stdout: ChildStdout,
    stderr_task: tokio::task::JoinHandle<()>,
}

impl FfmpegSession {
    pub(crate) async fn shutdown(mut self) {
        kill_and_reap(&mut self.child).await;
        self.stderr_task.abort();
    }
}

/// Compute bounded exponential backoff delay between reconnect attempts.
#[must_use]
pub const fn reconnect_backoff(attempt: u32) -> Duration {
    match attempt {
        0 | 1 => Duration::from_millis(250),
        2 => Duration::from_millis(500),
        3 => Duration::from_millis(1000),
        4 => Duration::from_millis(1500),
        _ => Duration::from_millis(2000),
    }
}

/// Build the `FFmpeg` command arguments for ATSC MPEG-TS remuxing.
#[must_use]
pub fn build_ffmpeg_args(config: &Config) -> Vec<String> {
    let audio_args = if config.audio_codec == "copy" {
        vec!["-c:a".to_string(), "copy".to_string()]
    } else {
        vec![
            "-c:a".to_string(),
            config.audio_codec.clone(),
            "-b:a".to_string(),
            config.audio_bitrate.clone(),
        ]
    };

    let mut ffmpeg_args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "info".to_string(),
        "-nostats".to_string(),
        "-rtsp_transport".to_string(),
        "tcp".to_string(),
        "-timeout".to_string(),
        "5000000".to_string(), // 5s socket I/O timeout in microseconds
        "-analyzeduration".to_string(),
        "500000".to_string(),
        "-probesize".to_string(),
        "1000000".to_string(),
        "-i".to_string(),
        config.rtsp_source.clone(),
        "-c:v".to_string(),
        "copy".to_string(),
        "-bsf:v".to_string(),
        "dump_extra".to_string(),
    ];
    ffmpeg_args.extend(audio_args);
    ffmpeg_args.extend([
        "-muxdelay".to_string(),
        config.half_buffer.clone(),
        "-muxpreload".to_string(),
        config.half_buffer.clone(),
        "-pat_period".to_string(),
        "0.1".to_string(),
        "-mpegts_flags".to_string(),
        "+initial_discontinuity+resend_headers".to_string(),
        "-f".to_string(),
        "mpegts".to_string(),
        "pipe:1".to_string(),
    ]);
    ffmpeg_args
}

fn build_ffmpeg_cmd(config: &Config) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(&config.ffmpeg_bin);
    cmd.args(build_ffmpeg_args(config))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    cmd
}

fn process_stderr_line(raw: &[u8], metrics: &RuntimeMetrics) {
    let decoded = String::from_utf8_lossy(raw);
    let safe_line = redact_rtsp_credentials(&decoded);
    metrics.observe_ffmpeg_stderr_line(&safe_line);
    let lower = safe_line.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("failed") || lower.contains("timed out") {
        warn!("[FFmpeg] {safe_line}");
    } else {
        debug!("[FFmpeg] {safe_line}");
    }
}

/// Drain `FFmpeg` stderr bytes with bounded per-line buffering and lossy UTF-8 decoding so
/// invalid UTF-8 bytes or unbounded progress output never abort stderr monitoring.
pub async fn consume_ffmpeg_stderr<R: AsyncRead + Unpin>(mut reader: R, metrics: &RuntimeMetrics) {
    let mut chunk = [0u8; STDERR_READ_CHUNK_BYTES];
    let mut line_buf = Vec::with_capacity(256);
    let mut discarding = false;

    loop {
        let n = match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                debug!("[FFmpeg] stderr read error: {e}");
                break;
            }
        };

        for &byte in &chunk[..n] {
            if byte == b'\n' || byte == b'\r' {
                if !line_buf.is_empty() {
                    process_stderr_line(&line_buf, metrics);
                    line_buf.clear();
                }
                discarding = false;
            } else if !discarding {
                if line_buf.len() < MAX_STDERR_LINE_BYTES {
                    line_buf.push(byte);
                } else {
                    discarding = true;
                }
            }
        }
    }

    if !line_buf.is_empty() {
        process_stderr_line(&line_buf, metrics);
    }
}

fn spawn_stderr_monitor(
    stderr: ChildStderr,
    metrics: Arc<RuntimeMetrics>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        consume_ffmpeg_stderr(stderr, &metrics).await;
    })
}

pub(crate) async fn kill_and_reap(child: &mut Child) {
    let _ = child.start_kill();
    let _ = tokio::time::timeout(REAP_TIMEOUT, child.wait()).await;
}

pub(crate) async fn wait_cancelled(
    disconnect_rx: &mut watch::Receiver<bool>,
    shutdown_rx: &mut watch::Receiver<bool>,
) {
    if *disconnect_rx.borrow() || *shutdown_rx.borrow() {
        return;
    }
    tokio::select! {
        res = disconnect_rx.changed() => {
            if res.is_ok() && !*disconnect_rx.borrow() {
                std::future::pending::<()>().await;
            }
        }
        res = shutdown_rx.changed() => {
            if res.is_ok() && !*shutdown_rx.borrow() {
                std::future::pending::<()>().await;
            }
        }
    }
}

pub(crate) async fn spawn_ffmpeg(
    config: &Config,
    disconnect_rx: &mut watch::Receiver<bool>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<(FfmpegSession, Vec<u8>), String> {
    if *disconnect_rx.borrow() || *shutdown_rx.borrow() {
        return Err("cancelled".to_string());
    }

    let mut cmd = build_ffmpeg_cmd(config);
    let mut child = cmd.spawn().map_err(|e| format!("spawn error: {e}"))?;
    let Some(mut stdout) = child.stdout.take() else {
        kill_and_reap(&mut child).await;
        return Err("failed to capture stdout".to_string());
    };
    let Some(stderr) = child.stderr.take() else {
        kill_and_reap(&mut child).await;
        return Err("failed to capture stderr".to_string());
    };
    let stderr_task = spawn_stderr_monitor(stderr, Arc::clone(&config.metrics));

    let mut initial_buf = vec![0u8; STREAM_CHUNK_BYTES];
    let read_res = tokio::select! {
        biased;
        () = wait_cancelled(disconnect_rx, shutdown_rx) => {
            kill_and_reap(&mut child).await;
            stderr_task.abort();
            return Err("cancelled".to_string());
        }
        res = tokio::time::timeout(config.initial_read_timeout, stdout.read(&mut initial_buf)) => res,
    };

    let n = match read_res {
        Ok(Ok(0)) => {
            kill_and_reap(&mut child).await;
            stderr_task.abort();
            return Err("EOF on initial read".to_string());
        }
        Ok(Ok(n)) => n,
        Ok(Err(e)) => {
            kill_and_reap(&mut child).await;
            stderr_task.abort();
            return Err(format!("read error: {e}"));
        }
        Err(_) => {
            kill_and_reap(&mut child).await;
            stderr_task.abort();
            return Err("initial read timed out".to_string());
        }
    };

    initial_buf.truncate(n);
    Ok((
        FfmpegSession {
            child,
            stdout,
            stderr_task,
        },
        initial_buf,
    ))
}
