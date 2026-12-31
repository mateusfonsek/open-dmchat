//! What browsers may do with the API: headers on every answer, and no changes
//! asked for by other origins.

use axum::{
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    middleware::Next,
    response::Response,
};

const HEADERS: [(HeaderName, &str); 5] = [
    (header::CACHE_CONTROL, "no-store"),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::X_FRAME_OPTIONS, "DENY"),
    // Answers are data: nothing in them may load or run.
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; frame-ancestors 'none'",
    ),
];

pub async fn protect(mut response: Response) -> Response {
    for (name, value) in HEADERS {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

/// Refuses a change that a page of another origin asked for. `SameSite`
/// cookies already stop other sites, but not other subdomains of this one.
pub async fn same_origin(request: Request, next: Next) -> Result<Response, StatusCode> {
    if !request.method().is_safe() && is_foreign(request.headers()) {
        tracing::warn!("rejected a change asked for by another origin");
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(request).await)
}

/// Every current browser sends `Sec-Fetch-Site`; older ones at least `Origin`,
/// compared with the host they asked. Neither means it is not a browser, so
/// nobody's cookies are being misused.
fn is_foreign(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return site != "same-origin" && site != "none";
    }
    let Some(origin) = headers.get(header::ORIGIN) else {
        return false;
    };
    let host = headers.get(header::HOST).map(HeaderValue::as_bytes);
    let origin = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"));
    origin.is_none_or(|(_, origin)| Some(origin.as_bytes()) != host)
}
