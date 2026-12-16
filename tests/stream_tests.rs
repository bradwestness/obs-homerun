#![cfg(unix)]

use axum::{
    extract::State,
    http::{header, Extensions, HeaderMap, HeaderValue, Method, StatusCode, Uri},
};
use futures_util::StreamExt;
use obs_homerun::{config::Config, stream::handle_stream};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("obs-homerun-{prefix}-{pid}-{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn write_script(&self, name: &str, body: &str) -> PathBuf {
        let script_path = self.path.join(name);
        fs::write(&script_path, body).expect("write mock script");
        let mut perms = fs::metadata(&script_path)
            .expect("script metadata")
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script_path, perms).expect("chmod +x");
        script_path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

async fn wait_until<F>(timeout: Duration, mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    pred()
}

fn process_exited(pid_file: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(pid_file) else {
        return false;
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        return false;
    };
    let status = std::process::Command::new("kill")
        .arg("-0")
        .arg(pid.to_string())
        .stderr(std::process::Stdio::null())
        .status();
    matches!(status, Ok(s) if !s.success())
}

#[tokio::test]
async fn test_viewer_disconnect_immediately_kills_ffmpeg_and_cleans_session() {
    let tmp = TempDirGuard::new("disconnect");
    let pid_file = tmp.path.join("ffmpeg.pid");
    let script = tmp.write_script(
        "mock-ffmpeg.sh",
        &format!(
            "#!/bin/sh\n\
             echo $$ > '{}'\n\
             echo '  Stream #0:0: Video: h264 (High), yuv420p, 1920x1080, 60 fps' >&2\n\
             echo '  Stream #0:1: Audio: aac (LC), 48000 Hz, stereo' >&2\n\
             printf 'TS_HEADER_CHUNK_0001'\n\
             exec sleep 30\n",
            pid_file.display()
        ),
    );

    let mut cfg = Config::from_env();
    cfg.ffmpeg_bin = script.to_string_lossy().into_owned();
    cfg.reconnect_grace = Duration::from_secs(5);
    cfg.read_stall_timeout = Duration::from_secs(10);
    let config = Arc::new(cfg);

    let mut headers = HeaderMap::new();
    headers.insert(header::USER_AGENT, HeaderValue::from_static("LG webOS TV"));

    let resp = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/auto/v1.1"),
        headers,
        Extensions::new(),
    )
    .await
    .expect("stream response");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(config.metrics.active_viewers(), 1);

    let mut stream = resp.into_body().into_data_stream();
    let first = stream
        .next()
        .await
        .expect("first chunk")
        .expect("chunk bytes");
    assert_eq!(&first[..], b"TS_HEADER_CHUNK_0001");

    // Wait briefly for stderr monitor to parse stream info.
    assert!(
        wait_until(Duration::from_secs(2), || {
            config.metrics.snapshot().media.has_video()
        })
        .await
    );

    // Simulate TV turning off by dropping the HTTP response body stream.
    drop(stream);

    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.active_viewers() == 0
        })
        .await,
        "viewer session should be cleaned up immediately on disconnect"
    );
    assert!(
        wait_until(Duration::from_secs(3), || process_exited(&pid_file)).await,
        "mock ffmpeg process should be killed and reaped on viewer disconnect"
    );
}

#[tokio::test]
async fn test_broadcaster_restart_reconnects_seamlessly_for_same_viewer() {
    let tmp = TempDirGuard::new("reconnect");
    let count_file = tmp.path.join("run.count");
    let script = tmp.write_script(
        "mock-ffmpeg-restart.sh",
        &format!(
            "#!/bin/sh\n\
             c=0\n\
             if [ -f '{cf}' ]; then c=$(cat '{cf}'); fi\n\
             c=$((c + 1))\n\
             echo $c > '{cf}'\n\
             if [ \"$c\" -eq 1 ]; then\n\
               printf 'CHUNK_ONE'\n\
               exit 0\n\
             elif [ \"$c\" -eq 2 ]; then\n\
               echo '[rtsp] Server returned 404 Not Found' >&2\n\
               exit 1\n\
             else\n\
               printf 'CHUNK_TWO'\n\
               exec sleep 30\n\
             fi\n",
            cf = count_file.display()
        ),
    );

    let mut cfg = Config::from_env();
    cfg.ffmpeg_bin = script.to_string_lossy().into_owned();
    cfg.reconnect_grace = Duration::from_secs(6);
    cfg.read_stall_timeout = Duration::from_secs(5);
    let config = Arc::new(cfg);

    let resp = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/auto/v1.1"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("stream response");

    let mut stream = resp.into_body().into_data_stream();
    let mut received = Vec::new();
    while received.len() < b"CHUNK_ONECHUNK_TWO".len() {
        let next = tokio::time::timeout(Duration::from_secs(6), stream.next())
            .await
            .expect("chunk timeout")
            .expect("stream ended early")
            .expect("stream chunk");
        received.extend_from_slice(&next);
    }

    assert_eq!(&received, b"CHUNK_ONECHUNK_TWO");

    let snap = config.metrics.snapshot();
    assert!(snap.total_reconnect_attempts >= 2);
    assert_eq!(snap.total_reconnect_successes, 1);
    assert_eq!(snap.viewers.len(), 1);
    assert_eq!(snap.viewers[0].reconnects, 1);

    drop(stream);
    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.active_viewers() == 0
        })
        .await
    );
}

#[tokio::test]
async fn test_viewer_disconnect_during_reconnect_aborts_grace_period() {
    let tmp = TempDirGuard::new("abort-reconnect");
    let count_file = tmp.path.join("run.count");
    let script = tmp.write_script(
        "mock-ffmpeg-fail-after-first.sh",
        &format!(
            "#!/bin/sh\n\
             c=0\n\
             if [ -f '{cf}' ]; then c=$(cat '{cf}'); fi\n\
             c=$((c + 1))\n\
             echo $c > '{cf}'\n\
             if [ \"$c\" -eq 1 ]; then\n\
               printf 'INITIAL'\n\
               exit 0\n\
             fi\n\
             exit 1\n",
            cf = count_file.display()
        ),
    );

    let mut cfg = Config::from_env();
    cfg.ffmpeg_bin = script.to_string_lossy().into_owned();
    cfg.reconnect_grace = Duration::from_secs(20);
    let config = Arc::new(cfg);

    let resp = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/auto/v1.1"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("stream response");

    let mut stream = resp.into_body().into_data_stream();
    let first = stream
        .next()
        .await
        .expect("initial chunk")
        .expect("chunk bytes");
    assert_eq!(&first[..], b"INITIAL");

    // Wait until the stream enters reconnect mode.
    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.snapshot().total_reconnect_attempts >= 1
        })
        .await
    );

    // Drop the viewer while inside the 20s reconnect grace window — cleanup must finish rapidly.
    drop(stream);
    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.active_viewers() == 0
        })
        .await,
        "reconnect loop must abort immediately when viewer disconnects"
    );
}

#[tokio::test]
async fn test_read_stall_triggers_proactive_reconnect() {
    let tmp = TempDirGuard::new("stall");
    let count_file = tmp.path.join("run.count");
    let script = tmp.write_script(
        "mock-ffmpeg-stall.sh",
        &format!(
            "#!/bin/sh\n\
             c=0\n\
             if [ -f '{cf}' ]; then c=$(cat '{cf}'); fi\n\
             c=$((c + 1))\n\
             echo $c > '{cf}'\n\
             if [ \"$c\" -eq 1 ]; then\n\
               printf 'BEFORE_STALL'\n\
               exec sleep 30\n\
             else\n\
               printf 'AFTER_STALL'\n\
               exec sleep 30\n\
             fi\n",
            cf = count_file.display()
        ),
    );

    let mut cfg = Config::from_env();
    cfg.ffmpeg_bin = script.to_string_lossy().into_owned();
    cfg.read_stall_timeout = Duration::from_millis(300);
    cfg.reconnect_grace = Duration::from_secs(5);
    let config = Arc::new(cfg);

    let resp = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/auto/v1.1"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("stream response");

    let mut stream = resp.into_body().into_data_stream();
    let mut received = Vec::new();
    while received.len() < b"BEFORE_STALLAFTER_STALL".len() {
        let next = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("chunk timeout")
            .expect("stream ended early")
            .expect("stream chunk");
        received.extend_from_slice(&next);
    }

    assert_eq!(&received, b"BEFORE_STALLAFTER_STALL");
    assert_eq!(config.metrics.snapshot().total_reconnect_successes, 1);

    // Graceful server shutdown immediately cleans up active stream.
    config.trigger_shutdown();
    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.active_viewers() == 0
        })
        .await,
        "trigger_shutdown should clean up active streams immediately"
    );
}

#[tokio::test]
async fn test_max_viewers_enforces_concurrent_cap_and_releases_on_disconnect() {
    let tmp = TempDirGuard::new("max-viewers");
    let script = tmp.write_script(
        "mock-ffmpeg-hold.sh",
        "#!/bin/sh\n\
         printf 'TS_DATA_CHUNK'\n\
         exec sleep 30\n",
    );

    let mut cfg = Config::from_env();
    cfg.ffmpeg_bin = script.to_string_lossy().into_owned();
    cfg.set_max_viewers(2);
    cfg.reconnect_grace = Duration::from_secs(1);
    let config = Arc::new(cfg);

    let resp1 = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/auto/v1.1"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("first viewer allowed");
    let mut stream1 = resp1.into_body().into_data_stream();
    let _ = stream1.next().await.expect("first chunk").expect("bytes");

    let resp2 = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/live"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("second viewer allowed");
    let mut stream2 = resp2.into_body().into_data_stream();
    let _ = stream2.next().await.expect("second chunk").expect("bytes");
    assert_eq!(config.metrics.active_viewers(), 2);

    // HEAD probes do not consume viewer slots.
    let head_resp = handle_stream(
        State(Arc::clone(&config)),
        Method::HEAD,
        Uri::from_static("/auto/v1.1"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("HEAD allowed when viewer slots full");
    assert_eq!(head_resp.status(), StatusCode::OK);

    // Third concurrent GET must be rejected with 503 Service Unavailable.
    let err = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/stream.ts"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect_err("third viewer must be rejected");
    assert_eq!(err, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(config.metrics.active_viewers(), 2);

    // Dropping one viewer releases its permit and allows a new viewer to connect.
    drop(stream1);
    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.active_viewers() == 1
        })
        .await,
        "dropped viewer should release slot"
    );

    let resp3 = handle_stream(
        State(Arc::clone(&config)),
        Method::GET,
        Uri::from_static("/stream.ts"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("new viewer allowed after slot released");
    let mut stream3 = resp3.into_body().into_data_stream();
    let _ = stream3.next().await.expect("third chunk").expect("bytes");

    drop(stream2);
    drop(stream3);
    assert!(
        wait_until(Duration::from_secs(3), || {
            config.metrics.active_viewers() == 0
        })
        .await
    );
}
