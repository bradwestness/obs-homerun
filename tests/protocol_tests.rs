use axum::{
    body::Bytes,
    extract::State,
    http::{Extensions, HeaderMap, Method, StatusCode, Uri},
    response::IntoResponse,
};
use obs_homerun::{
    config::{escape_xml, generate_uuid, Config, MediaMtxState},
    ffmpeg::consume_ffmpeg_stderr,
    handlers::{handle_connection_manager, handle_content_directory},
    metrics::{classify_user_agent, format_bitrate, format_bytes, RuntimeMetrics, ViewerState},
    probe::{
        parse_ffmpeg_stderr_line, parse_rtsp_describe_response, parse_sdp_media, probe_rtsp_ingest,
        redact_rtsp_credentials, sanitize_rtsp_url, IngestProbeStatus,
    },
    status::{
        format_uptime, handle_htmx_js, handle_index, handle_status_json, handle_status_partial,
        handle_style_css, parse_rtsp_host_port,
    },
    stream::{build_ffmpeg_args, handle_stream, reconnect_backoff},
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn test_uuid_generation() {
    let uuid1 = generate_uuid("OBS HomeRun");
    let uuid2 = generate_uuid("OBS HomeRun");
    let uuid3 = generate_uuid("Other Name");

    assert_eq!(uuid1, uuid2, "UUIDs for same name must be deterministic");
    assert_ne!(uuid1, uuid3, "UUIDs for different names must differ");

    // RFC 4122 format: 8-4-4-4-12 hex chars
    let parts: Vec<&str> = uuid1.split('-').collect();
    assert_eq!(parts.len(), 5, "UUID must have 5 hyphen-delimited segments");
    assert_eq!(parts[0].len(), 8);
    assert_eq!(parts[1].len(), 4);
    assert_eq!(parts[2].len(), 4);
    assert_eq!(parts[3].len(), 4);
    assert_eq!(parts[4].len(), 12);
}

#[test]
fn test_config_defaults() {
    let config = Config::from_env();
    assert_eq!(config.channel_number, "1.1");
    assert!((config.buffer_sec - 3.0).abs() < f64::EPSILON);
    assert_eq!(config.half_buffer, "1.5");
    assert_eq!(config.audio_codec, "ac3");
    assert_eq!(config.http_port, 5004);
}

#[test]
fn test_discover_json() {
    let config = Config::from_env();
    let json_str = config.discover_json();
    let val: serde_json::Value = serde_json::from_str(&json_str).expect("Valid JSON");

    assert_eq!(val["FriendlyName"], config.friendly_name);
    assert_eq!(val["ModelNumber"], "HDTV-1.0");
    assert_eq!(val["TunerCount"], 2);
}

#[test]
fn test_lineup_json() {
    let config = Config::from_env();
    let json_str = config.lineup_json();
    let val: serde_json::Value = serde_json::from_str(&json_str).expect("Valid JSON array");

    let arr = val.as_array().expect("Array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["GuideNumber"], config.channel_number);
    assert_eq!(arr[0]["GuideName"], config.friendly_name);
}

#[test]
fn test_device_xml() {
    let config = Config::from_env();
    let xml = config.device_xml();

    assert!(xml.contains("<friendlyName>"));
    assert!(xml.contains(&format!(
        "<friendlyName>{}</friendlyName>",
        config.friendly_name
    )));
    assert!(xml.contains(&format!("<UDN>uuid:{}</UDN>", config.device_uuid)));
    assert!(xml.contains("<modelNumber>HDTV-1.0</modelNumber>"));
}

#[tokio::test]
async fn test_connection_manager_soap() {
    let soap_body = Bytes::from(
        r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:GetProtocolInfo xmlns:u="urn:schemas-upnp-org:service:ConnectionManager:1"/></s:Body></s:Envelope>"#,
    );

    let resp = handle_connection_manager(Method::POST, soap_body).await;
    let body_bytes = axum::body::to_bytes(resp.into_response().into_body(), usize::MAX)
        .await
        .expect("Read response body");
    let body_str = String::from_utf8_lossy(&body_bytes);

    assert!(body_str.contains("GetProtocolInfoResponse"));
    assert!(body_str.contains("video/mpeg"));
}

#[tokio::test]
async fn test_content_directory_soap() {
    let config = Arc::new(Config::from_env());

    // 1. Root browse (ObjectID = 0)
    let soap_root = Bytes::from(
        r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:Browse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><ObjectID>0</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag></u:Browse></s:Body></s:Envelope>"#,
    );
    let resp_root = handle_content_directory(State(config.clone()), Method::POST, soap_root).await;
    let body_root = axum::body::to_bytes(resp_root.into_response().into_body(), usize::MAX)
        .await
        .expect("Read response body");
    let text_root = String::from_utf8_lossy(&body_root);

    assert!(text_root.contains("<NumberReturned>2</NumberReturned>"));
    assert!(text_root.contains("Tuner_1_0"));

    // 2. Item browse
    let soap_item = Bytes::from(
        r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:Browse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><ObjectID>v1</ObjectID><BrowseFlag>BrowseMetadata</BrowseFlag></u:Browse></s:Body></s:Envelope>"#,
    );
    let resp_item = handle_content_directory(State(config), Method::POST, soap_item).await;
    let body_item = axum::body::to_bytes(resp_item.into_response().into_body(), usize::MAX)
        .await
        .expect("Read response body");
    let text_item = String::from_utf8_lossy(&body_item);

    assert!(text_item.contains("object.item.videoItem.videoBroadcast"));
    assert!(text_item.contains("DLNA.ORG_OP=00"));
}

#[tokio::test]
async fn test_stream_head() {
    let config = Arc::new(Config::from_env());
    let resp = handle_stream(
        State(config),
        Method::HEAD,
        Uri::from_static("/auto/v1.1"),
        HeaderMap::new(),
        Extensions::new(),
    )
    .await
    .expect("HEAD response");

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get("transferMode.dlna.org").unwrap(),
        "Streaming"
    );
    assert_eq!(resp.headers().get("content-type").unwrap(), "video/mpeg");

    let cf = resp
        .headers()
        .get("contentFeatures.dlna.org")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cf.contains("DLNA.ORG_OP=00"));
    assert!(cf.contains("AVC_TS_HD_60_AC3_ISO"));
}

#[test]
fn test_runtime_metrics_viewer_guard_and_mediamtx_state() {
    let config = Config::from_env();
    assert_eq!(config.metrics.active_viewers(), 0);
    assert_eq!(config.metrics.total_connections(), 0);
    assert_eq!(config.metrics.mediamtx_state(), MediaMtxState::External);

    {
        let _g1 = config.metrics.track_viewer();
        let _g2 = config.metrics.track_viewer();
        assert_eq!(config.metrics.active_viewers(), 2);
        assert_eq!(config.metrics.total_connections(), 2);
    }

    assert_eq!(config.metrics.active_viewers(), 0);
    assert_eq!(config.metrics.total_connections(), 2);

    config
        .metrics
        .set_mediamtx_state(MediaMtxState::EmbeddedRunning);
    assert_eq!(
        config.metrics.mediamtx_state(),
        MediaMtxState::EmbeddedRunning
    );
}

#[test]
fn test_parse_rtsp_host_port_and_format_uptime() {
    assert_eq!(
        parse_rtsp_host_port("rtsp://127.0.0.1:8554/live/stream").as_deref(),
        Some("127.0.0.1:8554")
    );
    assert_eq!(
        parse_rtsp_host_port("rtsp://user:pass@10.0.0.5/live").as_deref(),
        Some("10.0.0.5:554")
    );
    assert_eq!(
        parse_rtsp_host_port("rtsp://[::1]:8554/live").as_deref(),
        Some("[::1]:8554")
    );
    assert_eq!(parse_rtsp_host_port("http://example.com"), None);

    assert_eq!(format_uptime(Duration::from_secs(42)), "42s");
    assert_eq!(format_uptime(Duration::from_secs(125)), "2m 05s");
    assert_eq!(format_uptime(Duration::from_secs(3661)), "1h 01m 01s");
    assert_eq!(format_uptime(Duration::from_secs(90_061)), "1d 01h 01m 01s");
}

#[tokio::test]
async fn test_status_page_htmx_partial_and_assets() {
    let config = Arc::new(Config::from_env());
    config
        .metrics
        .set_mediamtx_state(MediaMtxState::EmbeddedRunning);

    let index_html = handle_index(State(Arc::clone(&config))).await.0;
    assert!(index_html.contains("OBS HomeRun"));
    assert!(index_html.contains("hx-get=\"/ui/status\""));
    assert!(index_html.contains("hx-trigger=\"every 3s\""));
    assert!(index_html.contains("/static/htmx.min.js"));
    assert!(index_html.contains("/discover.json"));

    let partial_html = handle_status_partial(State(Arc::clone(&config))).await.0;
    assert!(partial_html.contains("id=\"status-panel\""));
    assert!(partial_html.contains("hx-swap-oob=\"true\""));
    assert!(partial_html.contains("Embedded · Running"));
    assert!(partial_html.contains("Audio / Video Stream Health"));
    assert!(partial_html.contains("Active Viewer Sessions"));

    let json_resp = handle_status_json(State(config)).await.into_response();
    assert_eq!(json_resp.status(), StatusCode::OK);
    let json_bytes = axum::body::to_bytes(json_resp.into_body(), usize::MAX)
        .await
        .expect("read status json");
    let json_val: serde_json::Value = serde_json::from_slice(&json_bytes).expect("valid json");
    assert_eq!(json_val["mediamtx_state"], "Embedded · Running");
    assert!(json_val["stream_health"].is_object());
    assert!(json_val["viewers"].is_array());

    let js_resp = handle_htmx_js().await.into_response();
    assert_eq!(js_resp.status(), StatusCode::OK);
    let css_resp = handle_style_css().await.into_response();
    assert_eq!(css_resp.status(), StatusCode::OK);
}

#[test]
fn test_ffmpeg_args_preserve_resilience_invariants() {
    let config = Config::from_env();
    let args = build_ffmpeg_args(&config);

    let timeout_pos = args.iter().position(|a| a == "-timeout").expect("-timeout");
    let input_pos = args.iter().position(|a| a == "-i").expect("-i");
    assert!(
        timeout_pos < input_pos,
        "-timeout must appear before -i in FFmpeg args"
    );
    assert_eq!(args[timeout_pos + 1], "5000000");

    let flags_pos = args
        .iter()
        .position(|a| a == "-mpegts_flags")
        .expect("-mpegts_flags");
    assert_eq!(args[flags_pos + 1], "+initial_discontinuity+resend_headers");

    assert_eq!(reconnect_backoff(1), Duration::from_millis(250));
    assert_eq!(reconnect_backoff(2), Duration::from_millis(500));
    assert_eq!(reconnect_backoff(3), Duration::from_millis(1000));
    assert_eq!(reconnect_backoff(5), Duration::from_millis(2000));
}

#[test]
fn test_diagnostics_helpers_and_ffmpeg_stderr_parsing() {
    assert_eq!(
        classify_user_agent(Some("Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)")),
        "Samsung Tizen TV"
    );
    assert_eq!(classify_user_agent(Some("Lavf/60.16.100")), "FFmpeg / Lavf");
    assert_eq!(classify_user_agent(None), "DLNA / TV Client");

    assert_eq!(format_bitrate(0), "0 bps");
    assert_eq!(format_bitrate(384_000), "384 Kbps");
    assert_eq!(format_bitrate(8_500_000), "8.50 Mbps");

    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(2048), "2.0 KB");
    assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");

    assert_eq!(
        sanitize_rtsp_url("rtsp://secret:pass@10.0.0.5:8554/live/stream"),
        "rtsp://10.0.0.5:8554/live/stream"
    );

    let mut media = obs_homerun::metrics::StreamMediaInfo::default();
    assert_eq!(
        parse_ffmpeg_stderr_line(
            "  Stream #0:0: Video: h264 (High), yuv420p(tv, bt709), 1920x1080 [SAR 1:1 DAR 16:9], 60 fps, 60 tbr",
            &mut media
        ),
        None
    );
    assert_eq!(
        parse_ffmpeg_stderr_line(
            "  Stream #0:1: Audio: aac (LC), 48000 Hz, stereo, fltp",
            &mut media
        ),
        None
    );
    // Output stream line must not overwrite input metadata.
    assert_eq!(
        parse_ffmpeg_stderr_line(
            "  Stream #1:1: Audio: ac3, 48000 Hz, stereo, fltp, 384 kb/s",
            &mut media
        ),
        None
    );
    assert_eq!(media.video_summary(), "H.264 · 1920x1080 · 60 fps");
    assert_eq!(media.audio_summary(), "AAC · 48 kHz · stereo");

    let err = parse_ffmpeg_stderr_line("[rtsp @ 0x1] Server returned 404 Not Found", &mut media);
    assert!(err.is_some());
}

#[test]
fn test_sdp_and_rtsp_describe_parsing() {
    let sdp = "\
v=0\r\n\
o=- 0 0 IN IP4 127.0.0.1\r\n\
s=OBS Stream\r\n\
m=video 0 RTP/AVP 96\r\n\
a=rtpmap:96 H264/90000\r\n\
a=framerate:60\r\n\
m=audio 0 RTP/AVP 97\r\n\
a=rtpmap:97 mpeg4-generic/48000/2\r\n";

    let media = parse_sdp_media(sdp);
    assert_eq!(media.video_codec.as_deref(), Some("H.264"));
    assert_eq!(media.video_fps.as_deref(), Some("60 fps"));
    assert_eq!(media.audio_codec.as_deref(), Some("AAC"));
    assert_eq!(media.audio_sample_rate.as_deref(), Some("48 kHz"));
    assert_eq!(media.audio_channels.as_deref(), Some("stereo"));

    let ok_resp = format!(
        "RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: {}\r\n\r\n{sdp}",
        sdp.len()
    );
    assert!(matches!(
        parse_rtsp_describe_response(&ok_resp),
        IngestProbeStatus::Live(_)
    ));
    assert_eq!(
        parse_rtsp_describe_response("RTSP/1.0 404 Not Found\r\nCSeq: 1\r\n\r\n"),
        IngestProbeStatus::Standby
    );
}

#[tokio::test]
async fn test_probe_rtsp_ingest_against_mock_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut req_buf = [0u8; 512];
        let _ = socket.read(&mut req_buf).await;
        let sdp = "v=0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\nm=audio 0 RTP/AVP 97\r\na=rtpmap:97 mpeg4-generic/48000/2\r\n";
        let resp = format!(
            "RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
            sdp.len()
        );
        let _ = socket.write_all(resp.as_bytes()).await;
    });

    let url = format!("rtsp://{addr}/live/stream");
    let report = probe_rtsp_ingest(&url).await;
    server.await.expect("server task");

    assert!(report.tcp_reachable);
    assert!(report.latency_ms.is_some());
    match report.status {
        IngestProbeStatus::Live(media) => {
            assert_eq!(media.video_codec.as_deref(), Some("H.264"));
            assert_eq!(media.audio_codec.as_deref(), Some("AAC"));
        }
        other => panic!("expected Live probe status, got {other:?}"),
    }
}

#[tokio::test]
async fn test_status_page_renders_active_viewer_sessions() {
    let config = Arc::new(Config::from_env());
    config.metrics.observe_ffmpeg_stderr_line(
        "  Stream #0:0: Video: h264 (High), yuv420p, 1920x1080, 60 fps",
    );
    config
        .metrics
        .observe_ffmpeg_stderr_line("  Stream #0:1: Audio: aac (LC), 48000 Hz, stereo");

    let guard = config.metrics.track_viewer_session(
        "192.168.1.42".to_string(),
        Some("Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)"),
        "/auto/v1.1".to_string(),
    );
    guard.set_state(ViewerState::Streaming);
    guard.record_bytes(256 * 1024);

    let partial = handle_status_partial(State(Arc::clone(&config))).await.0;
    assert!(partial.contains("Samsung Tizen TV"));
    assert!(partial.contains("192.168.1.42"));
    assert!(partial.contains("H.264 · 1920x1080 · 60 fps"));
    assert!(partial.contains("AAC · 48 kHz · stereo"));
    assert!(partial.contains("Healthy · A/V Locked"));

    drop(guard);
    assert_eq!(config.metrics.active_viewers(), 0);
}

#[tokio::test]
async fn test_xml_escaping_in_device_xml_and_didl_soap() {
    assert_eq!(
        escape_xml("A & <B> \"C\" 'D'"),
        "A &amp; &lt;B&gt; &quot;C&quot; &apos;D&apos;"
    );

    let mut cfg = Config::from_env();
    cfg.friendly_name = "Sports & <News> \"Live\" 'HD'".to_string();
    cfg.channel_number = "1.1&<2>".to_string();
    cfg.host_ip = "10.0.0.5&x".to_string();
    cfg.device_uuid = "uuid<1>&2".to_string();

    let device_xml = cfg.device_xml();
    assert!(device_xml.contains(
        "<friendlyName>Sports &amp; &lt;News&gt; &quot;Live&quot; &apos;HD&apos;</friendlyName>"
    ));
    assert!(device_xml.contains("<UDN>uuid:uuid&lt;1&gt;&amp;2</UDN>"));
    assert!(device_xml.contains("http://10.0.0.5&amp;x:5004/dms/ContentDirectory"));
    assert!(!device_xml.contains("<News>"));

    // Inside SOAP <Result>, DIDL-Lite text must be double-escaped so outer SOAP and inner DIDL-Lite
    // XML parsers both receive well-formed XML.
    let didl_item = cfg.didl_item();
    assert!(didl_item.contains(
        "&lt;dc:title&gt;Sports &amp;amp; &amp;lt;News&amp;gt; &amp;quot;Live&amp;quot; &amp;apos;HD&amp;apos;&lt;/dc:title&gt;"
    ));
    assert!(didl_item
        .contains("&lt;upnp:channelNr&gt;1.1&amp;amp;&amp;lt;2&amp;gt;&lt;/upnp:channelNr&gt;"));
    assert!(!didl_item.contains("<News>"));
    assert!(!didl_item.contains("</Result>"));

    let config = Arc::new(cfg);
    let soap_root = Bytes::from(
        r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:Browse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><ObjectID>0</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag></u:Browse></s:Body></s:Envelope>"#,
    );
    let resp = handle_content_directory(State(config), Method::POST, soap_root).await;
    let body = axum::body::to_bytes(resp.into_response().into_body(), usize::MAX)
        .await
        .expect("read soap body");
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains(
        "Sports &amp;amp; &amp;lt;News&amp;gt; &amp;quot;Live&amp;quot; &amp;apos;HD&amp;apos;"
    ));
    assert!(!text.contains("<News>"));
}

#[tokio::test]
async fn test_rtsp_credential_redaction_and_case_insensitive_urls() {
    assert_eq!(
        parse_rtsp_host_port("RTSP://obsuser:secretpass@10.0.0.5:8554/live/stream").as_deref(),
        Some("10.0.0.5:8554")
    );
    assert_eq!(
        parse_rtsp_host_port("RTSPS://user:p@ss@10.0.0.5?token=a@b#frag").as_deref(),
        Some("10.0.0.5:554")
    );
    assert_eq!(
        sanitize_rtsp_url("RTSP://obsuser:secretpass@10.0.0.5:8554/live/stream"),
        "rtsp://10.0.0.5:8554/live/stream"
    );
    assert_eq!(
        sanitize_rtsp_url("Rtsps://user:p@ss@10.0.0.5:8322?email=a@b#top"),
        "rtsps://10.0.0.5:8322?email=a@b#top"
    );

    let redacted = redact_rtsp_credentials(
        "[rtsp @ 0x1] Error opening input 'RTSP://obsuser:secretpass@10.0.0.5:8554/live': Server returned 404 Not Found",
    );
    assert!(!redacted.contains("obsuser"));
    assert!(!redacted.contains("secretpass"));
    assert!(redacted.contains("[rtsp @ 0x1]"));
    assert!(redacted.contains("'rtsp://10.0.0.5:8554/live':"));

    let mut cfg = Config::from_env();
    cfg.rtsp_source = "RTSP://obsuser:secretpass@127.0.0.1:1/live/stream".to_string();
    let config = Arc::new(cfg);

    config.metrics.observe_ffmpeg_stderr_line(
        "rtsp://obsuser:secretpass@127.0.0.1:1/live/stream: Server returned 404 Not Found",
    );
    let snap = config.metrics.snapshot();
    let err = snap.last_error.as_deref().expect("error recorded");
    assert!(!err.contains("secretpass"));
    assert!(!err.contains("obsuser"));
    assert!(err.contains("404 Not Found"));

    config
        .metrics
        .record_error("Reconnect failed: rtsp://obsuser:secretpass@127.0.0.1:1/live");
    let partial = handle_status_partial(State(Arc::clone(&config))).await.0;
    assert!(!partial.contains("secretpass"));
    assert!(!partial.contains("obsuser"));

    let json_resp = handle_status_json(State(config)).await.into_response();
    let json_bytes = axum::body::to_bytes(json_resp.into_body(), usize::MAX)
        .await
        .expect("read status json");
    let json_text = String::from_utf8_lossy(&json_bytes);
    assert!(!json_text.contains("secretpass"));
    assert!(!json_text.contains("obsuser"));
}

#[tokio::test]
async fn test_probe_cache_coalesces_concurrent_status_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let accept_count = Arc::new(AtomicUsize::new(0));
    let accept_count_server = Arc::clone(&accept_count);

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            accept_count_server.fetch_add(1, Ordering::SeqCst);
            let mut req_buf = [0u8; 512];
            let _ = socket.read(&mut req_buf).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            let sdp = "v=0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n";
            let resp = format!(
                "RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
                sdp.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });

    let mut cfg = Config::from_env();
    cfg.rtsp_source = format!("rtsp://{addr}/live/stream");
    let config = Arc::new(cfg);

    let mut handles = Vec::new();
    for _ in 0..16 {
        let c = Arc::clone(&config);
        handles.push(tokio::spawn(async move {
            let resp = handle_status_json(State(c)).await.into_response();
            let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .expect("read body");
            let val: serde_json::Value = serde_json::from_slice(&bytes).expect("valid json");
            assert_eq!(val["ingest"]["state"], "live");
        }));
    }

    for h in handles {
        h.await.expect("status task");
    }
    server.abort();

    assert_eq!(
        accept_count.load(Ordering::SeqCst),
        1,
        "concurrent status requests must coalesce into a single outbound RTSP probe"
    );
}

#[tokio::test]
async fn test_ffmpeg_stderr_monitor_handles_non_utf8_and_oversized_lines() {
    let metrics = RuntimeMetrics::new();
    let mut payload = Vec::new();
    payload.extend_from_slice(b"binary metadata \xff\xfe\x80 title\n");
    payload.extend_from_slice(&vec![b'x'; 10_000]);
    payload.push(b'\n');
    payload.extend_from_slice(b"  Stream #0:0: Video: h264 (High), yuv420p, 1920x1080, 60 fps\r\n");
    payload.extend_from_slice(
        b"rtsp://obsuser:supersecret@10.0.0.5:8554/live/stream: Server returned 404 Not Found\n",
    );

    consume_ffmpeg_stderr(std::io::Cursor::new(payload), &metrics).await;

    let snap = metrics.snapshot();
    assert_eq!(snap.media.video_summary(), "H.264 · 1920x1080 · 60 fps");
    let err = snap.last_error.as_deref().expect("error captured");
    assert!(err.contains("404 Not Found"));
    assert!(!err.contains("supersecret"));
    assert!(!err.contains("obsuser"));
}
