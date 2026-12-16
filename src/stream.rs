use crate::config::Config;
pub use crate::ffmpeg::{build_ffmpeg_args, reconnect_backoff};
use crate::ffmpeg::{spawn_ffmpeg, wait_cancelled, FfmpegSession, STREAM_CHUNK_BYTES};
use crate::metrics::{ViewerGuard, ViewerState};
use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{header, Extensions, HeaderMap, HeaderValue, Method, Response, StatusCode, Uri},
};
use futures_util::Stream;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::{watch, OwnedSemaphorePermit};
use tokio_util::io::ReaderStream;
use tracing::{debug, error, info, warn};

const DUPLEX_CAPACITY_BYTES: usize = 131_072;
const MAX_INITIAL_RETRIES: u32 = 3;
const INITIAL_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Wraps the HTTP response body stream so dropping the connection immediately notifies the pump task.
struct DisconnectStream<S> {
    inner: S,
    disconnect_tx: watch::Sender<bool>,
}

impl<S: Stream + Unpin> Stream for DisconnectStream<S> {
    type Item = S::Item;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.get_mut().inner).poll_next(cx)
    }
}

impl<S> Drop for DisconnectStream<S> {
    fn drop(&mut self) {
        let _ = self.disconnect_tx.send(true);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PumpOutcome {
    ViewerDisconnected,
    SourceEnded,
    SourceStalled,
    SourceError(String),
}

async fn write_chunk_or_cancel(
    duplex_write: &mut DuplexStream,
    chunk: &[u8],
    write_timeout: Duration,
    disconnect_rx: &mut watch::Receiver<bool>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        biased;
        () = wait_cancelled(disconnect_rx, shutdown_rx) => false,
        res = tokio::time::timeout(write_timeout, duplex_write.write_all(chunk)) => {
            match res {
                Ok(Ok(())) => true,
                Ok(Err(e)) => {
                    debug!("[Stream] Client write closed: {e}");
                    false
                }
                Err(_) => {
                    warn!("[Stream] Client write stalled for {write_timeout:?}; disconnecting viewer.");
                    false
                }
            }
        }
    }
}

async fn pump_session(
    session: &mut FfmpegSession,
    duplex_write: &mut DuplexStream,
    config: &Config,
    viewer_guard: &ViewerGuard,
    disconnect_rx: &mut watch::Receiver<bool>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> PumpOutcome {
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    loop {
        let read_outcome = tokio::select! {
            biased;
            () = wait_cancelled(disconnect_rx, shutdown_rx) => {
                return PumpOutcome::ViewerDisconnected;
            }
            res = tokio::time::timeout(config.read_stall_timeout, session.stdout.read(&mut buf)) => res,
        };

        let n = match read_outcome {
            Ok(Ok(0)) => return PumpOutcome::SourceEnded,
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return PumpOutcome::SourceError(e.to_string()),
            Err(_) => return PumpOutcome::SourceStalled,
        };

        if !write_chunk_or_cancel(
            duplex_write,
            &buf[..n],
            config.write_stall_timeout,
            disconnect_rx,
            shutdown_rx,
        )
        .await
        {
            return PumpOutcome::ViewerDisconnected;
        }
        viewer_guard.record_bytes(n as u64);
    }
}

async fn attempt_reconnect(
    config: &Config,
    duplex_write: &mut DuplexStream,
    viewer_guard: &ViewerGuard,
    disconnect_rx: &mut watch::Receiver<bool>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Option<FfmpegSession> {
    if config.reconnect_grace.is_zero() {
        return None;
    }

    let deadline = tokio::time::Instant::now() + config.reconnect_grace;
    let mut attempt: u32 = 0;

    while tokio::time::Instant::now() < deadline {
        if *disconnect_rx.borrow() || *shutdown_rx.borrow() {
            return None;
        }

        attempt = attempt.saturating_add(1);
        viewer_guard.record_reconnect_attempt(attempt);

        let now = tokio::time::Instant::now();
        let remaining = deadline.saturating_duration_since(now);
        let delay = reconnect_backoff(attempt).min(remaining);

        tokio::select! {
            biased;
            () = wait_cancelled(disconnect_rx, shutdown_rx) => return None,
            () = tokio::time::sleep(delay) => {}
        }

        if tokio::time::Instant::now() >= deadline {
            break;
        }

        match spawn_ffmpeg(config, disconnect_rx, shutdown_rx).await {
            Ok((new_session, new_buf)) => {
                if !write_chunk_or_cancel(
                    duplex_write,
                    &new_buf,
                    config.write_stall_timeout,
                    disconnect_rx,
                    shutdown_rx,
                )
                .await
                {
                    new_session.shutdown().await;
                    return None;
                }
                viewer_guard.record_bytes(new_buf.len() as u64);
                viewer_guard.record_reconnect_success();
                info!("[Stream] Reconnected successfully on attempt {attempt}! Resuming playback.");
                return Some(new_session);
            }
            Err(e) => {
                if *disconnect_rx.borrow() || *shutdown_rx.borrow() {
                    return None;
                }
                debug!("[Stream] Reconnect attempt {attempt} failed: {e}");
                config
                    .metrics
                    .record_error(format!("Reconnect failed: {e}"));
            }
        }
    }

    None
}

async fn run_stream_task(
    config: Arc<Config>,
    viewer_guard: ViewerGuard,
    viewer_permit: OwnedSemaphorePermit,
    first_session: FfmpegSession,
    initial_buf: Vec<u8>,
    mut duplex_write: DuplexStream,
    mut disconnect_rx: watch::Receiver<bool>,
) {
    let mut shutdown_rx = config.subscribe_shutdown();
    viewer_guard.set_state(ViewerState::Streaming);

    if !write_chunk_or_cancel(
        &mut duplex_write,
        &initial_buf,
        config.write_stall_timeout,
        &mut disconnect_rx,
        &mut shutdown_rx,
    )
    .await
    {
        debug!(
            "[Stream] Viewer #{} disconnected before initial buffer sent.",
            viewer_guard.id()
        );
        first_session.shutdown().await;
        drop(viewer_permit);
        return;
    }
    viewer_guard.record_bytes(initial_buf.len() as u64);

    let mut current_session = first_session;
    loop {
        let outcome = pump_session(
            &mut current_session,
            &mut duplex_write,
            &config,
            &viewer_guard,
            &mut disconnect_rx,
            &mut shutdown_rx,
        )
        .await;
        current_session.shutdown().await;

        match outcome {
            PumpOutcome::ViewerDisconnected => {
                info!(
                    "[Stream] Viewer #{} disconnected; FFmpeg cleaned up.",
                    viewer_guard.id()
                );
                break;
            }
            PumpOutcome::SourceEnded => {
                info!(
                    "[Stream] Broadcaster stream ended for viewer #{}.",
                    viewer_guard.id()
                );
            }
            PumpOutcome::SourceStalled => {
                warn!(
                    "[Stream] RTSP read stalled for {:?} on viewer #{}; restarting FFmpeg...",
                    config.read_stall_timeout,
                    viewer_guard.id()
                );
                config
                    .metrics
                    .record_error("RTSP ingest read stalled; reconnecting");
            }
            PumpOutcome::SourceError(e) => {
                warn!(
                    "[Stream] FFmpeg stdout error on viewer #{}: {e}",
                    viewer_guard.id()
                );
                config
                    .metrics
                    .record_error(format!("Stream read error: {e}"));
            }
        }

        info!(
            "[Stream] Attempting reconnect for viewer #{} (grace period {:.1}s)...",
            viewer_guard.id(),
            config.reconnect_grace.as_secs_f64()
        );
        if let Some(reconnected) = attempt_reconnect(
            &config,
            &mut duplex_write,
            &viewer_guard,
            &mut disconnect_rx,
            &mut shutdown_rx,
        )
        .await
        {
            current_session = reconnected;
        } else {
            if !*disconnect_rx.borrow() && !*shutdown_rx.borrow() {
                warn!(
                    "[Stream] Broadcaster did not reconnect within {:.1}s for viewer #{}. Closing stream.",
                    config.reconnect_grace.as_secs_f64(),
                    viewer_guard.id()
                );
            }
            break;
        }
    }

    drop(viewer_permit);
}

fn extract_client_addr(extensions: &Extensions, headers: &HeaderMap) -> String {
    if let Some(forwarded) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return forwarded.to_string();
    }
    extensions.get::<ConnectInfo<SocketAddr>>().map_or_else(
        || "local".to_string(),
        |ConnectInfo(addr)| addr.ip().to_string(),
    )
}

fn dlna_stream_response_builder() -> axum::http::response::Builder {
    Response::builder()
        .header(
            header::SERVER,
            HeaderValue::from_static("Linux/UPnP/1.0 DLNADOC/1.50 VirtualHDTV/1.0"),
        )
        .header(header::CONNECTION, HeaderValue::from_static("close"))
        .header(header::CONTENT_TYPE, HeaderValue::from_static("video/mpeg"))
        .header(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))
        .header(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        )
        .header(
            "transferMode.dlna.org",
            HeaderValue::from_static("Streaming"),
        )
        .header(
            "contentFeatures.dlna.org",
            HeaderValue::from_static(
                "DLNA.ORG_PN=AVC_TS_HD_60_AC3_ISO;DLNA.ORG_OP=00;DLNA.ORG_FLAGS=01700000000000000000000000000000",
            ),
        )
}

pub async fn handle_stream(
    State(config): State<Arc<Config>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Response<Body>, StatusCode> {
    let builder = dlna_stream_response_builder();

    if method == Method::HEAD {
        return Ok(builder.status(StatusCode::OK).body(Body::empty()).unwrap());
    }

    let Some(viewer_permit) = config.try_acquire_viewer_slot() else {
        warn!(
            "[Stream] Rejecting viewer ({}): max concurrent viewers ({}) reached.",
            uri.path(),
            config.max_viewers
        );
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    };

    let client_addr = extract_client_addr(&extensions, &headers);
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok());
    let viewer_guard = config.metrics.track_viewer_session(
        client_addr.clone(),
        user_agent,
        uri.path().to_string(),
    );

    info!(
        "[Stream] Viewer #{} connected from {client_addr} ({}), establishing stream pipeline...",
        viewer_guard.id(),
        uri.path()
    );

    let (disconnect_tx, mut disconnect_rx) = watch::channel(false);
    let mut shutdown_rx = config.subscribe_shutdown();

    let mut initial_attempt = 0;
    let (first_session, initial_buf) = loop {
        initial_attempt += 1;
        match spawn_ffmpeg(&config, &mut disconnect_rx, &mut shutdown_rx).await {
            Ok(res) => break res,
            Err(e) => {
                config
                    .metrics
                    .record_error(format!("Ingest connect failed: {e}"));
                if initial_attempt >= MAX_INITIAL_RETRIES || *shutdown_rx.borrow() {
                    error!(
                        "[Stream] Failed to connect viewer #{} after {initial_attempt} attempts: {e}",
                        viewer_guard.id()
                    );
                    return Err(StatusCode::BAD_GATEWAY);
                }
                warn!(
                    "[Stream] Connection attempt {initial_attempt}/{MAX_INITIAL_RETRIES} failed ({e}), retrying..."
                );
                tokio::select! {
                    () = wait_cancelled(&mut disconnect_rx, &mut shutdown_rx) => {
                        return Err(StatusCode::SERVICE_UNAVAILABLE);
                    }
                    () = tokio::time::sleep(INITIAL_RETRY_DELAY) => {}
                }
            }
        }
    };

    let (duplex_read, duplex_write) = tokio::io::duplex(DUPLEX_CAPACITY_BYTES);
    let stream_config = Arc::clone(&config);

    tokio::spawn(run_stream_task(
        stream_config,
        viewer_guard,
        viewer_permit,
        first_session,
        initial_buf,
        duplex_write,
        disconnect_rx,
    ));

    let tracked_stream = DisconnectStream {
        inner: ReaderStream::new(duplex_read),
        disconnect_tx,
    };
    let body = Body::from_stream(tracked_stream);
    Ok(builder.status(StatusCode::OK).body(body).unwrap())
}
