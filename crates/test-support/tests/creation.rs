//! The same form fixture is submitted by the web tests and through the API here.
use dmchat_test_support::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;

const IG: &str = "17840000000000001";

fn form(mask: u8) -> Value {
    let answers: Value = serde_json::from_str(include_str!("fixtures/link-answers.json")).unwrap();
    json!({"answers":answers,"toggles":{
        "like_comment":mask&1!=0,"public_reply":mask&2!=0,
        "welcome_message":mask&4!=0,"ask_to_follow":mask&8!=0
    }})
}

struct Draft<'a> {
    app: &'a TestApp,
    cookie: String,
    uri: String,
}

impl<'a> Draft<'a> {
    async fn new(app: &'a TestApp) -> Self {
        let (cookie, account) = app.sign_in_account("portfolio", IG).await;
        let base = format!("/api/accounts/{account}/automations");
        let res = app
            .send_json(
                "POST",
                &base,
                &cookie,
                &json!({"template_id":"comment-to-dm-link","language":"en"}),
            )
            .await;
        assert_eq!(res.status, 201);
        let uri = format!("{base}/{}", res.json()["id"].as_str().unwrap());
        Self { app, cookie, uri }
    }

    async fn reject(&self, body: &Value, field: &str, code: &str) -> Value {
        let res = self
            .app
            .send_json("PUT", &self.uri, &self.cookie, body)
            .await;
        assert_eq!(res.status, 422, "{field} {code}");
        let data = res.json();
        let errors = data["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["field"], field);
        assert_eq!(errors[0]["code"], code, "{field}");
        errors[0].clone()
    }

    async fn assert_unsaved(&self) {
        let res = self
            .app
            .send_json(
                "POST",
                &format!("{}/activate", self.uri),
                &self.cookie,
                &json!({"revision":0}),
            )
            .await;
        assert_eq!(res.status, 422);
        let detail = self
            .app
            .with_cookie("GET", &self.uri, &self.cookie)
            .await
            .json();
        assert_eq!(detail["revision"], 0);
        assert_eq!(detail["draft_saved"], false);
        assert_eq!(detail["status"], "draft");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn malformed_forms_return_one_error_per_field_and_never_save(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let draft = Draft::new(&app).await;
    for (group, code) in [("answers", "unknown_answer"), ("toggles", "unknown_toggle")] {
        let mut body = form(15);
        body[group]["typo"] = json!(false);
        draft.reject(&body, "typo", code).await;
        for field in form(15)[group].as_object().unwrap().keys() {
            let mut body = form(15);
            body[group][field] = json!(42);
            draft.reject(&body, field, "invalid").await;
        }
    }
    for (field, value) in [
        ("keywords", json!("link")),
        ("exclude_keywords", json!([true])),
        ("include_replies", json!("false")),
        ("public_reply_variants", json!([null])),
        (
            "link_buttons",
            json!([{"title":3,"url":"https://example.com"}]),
        ),
    ] {
        let mut body = form(15);
        body["answers"][field] = value;
        draft.reject(&body, field, "invalid").await;
    }
    for (positive, excluded) in [("link", "LÍNK!"), ("send link", "Send,\nlink"), ("❤️", "❤")]
    {
        let mut body = form(15);
        body["answers"]["keywords"] = json!([positive, "guide"]);
        body["answers"]["exclude_keywords"] = json!(["no", excluded]);
        assert_eq!(
            draft
                .reject(&body, "exclude_keywords", "keyword_conflict")
                .await["index"],
            1
        );
    }
    draft.assert_unsaved().await;
}
