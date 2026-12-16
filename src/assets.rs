use axum::{
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
};

const HTMX_JS: &str = include_str!("assets/htmx.min.js");
const PICO_CSS: &str = include_str!("assets/pico.min.css");
const STYLE_CSS: &str = include_str!("assets/style.css");
const LOGO_PNG: &[u8] = include_bytes!("assets/logo.png");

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
