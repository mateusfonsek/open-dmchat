//! Exercise the HTTP transport against synthetic Graph responses.
use axum::{Router, http::StatusCode, routing::get};
use dmchat_channel_instagram::graph::{
    AppUsage, GraphApi, GraphError, GraphMethod, GraphRequest, GraphUsage, HttpGraphApi,
};

async fn usage(business: &'static str, app: &'static str, body: &'static str) -> GraphUsage {
    let router = Router::new().route(
        "/",
        get(move || async move {
            (
                StatusCode::TOO_MANY_REQUESTS,
                [
                    ("X-Business-Use-Case-Usage", business),
                    ("X-App-Usage", app),
                ],
                body,
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = HttpGraphApi::new(format!("http://{}", listener.local_addr().unwrap()));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let error = api
        .call(GraphRequest::new(GraphMethod::Get, "/", ""))
        .await
        .unwrap_err();
    server.abort();
    assert!(!format!("{error:?} {error}").contains("business-sentinel"));
    let GraphError::Api { usage, .. } = error else {
        panic!("expected a Graph rejection")
    };
    usage
}

#[tokio::test]
async fn graph_errors_keep_usage_without_business_ids() {
    let business = r#"{"business-sentinel":[{"type":"instagram","estimated_time_to_regain_access":3},{"estimated_time_to_regain_access":0}],"other":[{"estimated_time_to_regain_access":2}]}"#;
    let app = r#"{"call_count":100,"total_cputime":28,"total_time":31}"#;
    let expected = GraphUsage {
        regain_minutes: Some(3),
        app: Some(AppUsage {
            call_count: 100,
            total_cputime: 28,
            total_time: 31,
        }),
    };
    for body in [r#"{"error":{"code":4}}"#, ""] {
        assert_eq!(usage(business, app, body).await, expected);
    }
    assert_eq!(usage(business, "invalid", "").await.regain_minutes, Some(3));
    for malformed in [
        "bad json",
        "[]",
        r#"{"business-sentinel":[{"estimated_time_to_regain_access":0},{"estimated_time_to_regain_access":-1},{"estimated_time_to_regain_access":"5"}]}"#,
    ] {
        let parsed = usage(malformed, app, "").await;
        assert_eq!(parsed.regain_minutes, None);
        assert_eq!(parsed.app, expected.app);
    }
}
