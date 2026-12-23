use std::cell::Cell;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::Problem;
use super::github::{Call, Net, PROJECT, Reply, SCOPE, SIGN_IN};

pub(super) const REQUEST: &str = "https://example.com/pull/1";
const FOLDER: &str = "fixtures/octo-1021";
const SHA: &str = "0000000000000000000000000000000000000000";

#[derive(Default)]
pub(super) struct Demo {
    asked: Cell<u8>,
}

impl Net for Demo {
    fn send(&self, call: &Call) -> Result<Reply, Problem> {
        let path = call.path.split('?').next().unwrap_or_default();
        let fork = json!({
            "full_name": "demo-account/virtual_devices", "default_branch": "main", "fork": true,
        });
        let (status, body) = match (path.rsplit('/').next().unwrap_or_default(), &call.body) {
            ("code", _) => (
                200,
                json!({
                    "device_code": "demo", "user_code": "DEMO-1234",
                    "verification_uri": SIGN_IN, "expires_in": 900, "interval": 1,
                }),
            ),
            ("access_token", _) if self.asked.replace(1) == 0 => {
                (200, json!({"error": "authorization_pending"}))
            }
            ("access_token", _) => (200, json!({"access_token": "demo", "scope": SCOPE})),
            ("user", _) => (200, json!({"login": "demo-account", "id": 1})),
            ("virtual_devices", _) => (
                200,
                json!({
                    "full_name": path.trim_start_matches("/repos/"), "default_branch": "main",
                    "source": {"full_name": PROJECT, "default_branch": "main"},
                }),
            ),
            ("forks", None) => (200, json!([fork])),
            ("forks", Some(_)) => (202, fork),
            ("pulls", None) => (200, json!([])),
            ("pulls", Some(_)) => (201, json!({"html_url": REQUEST})),
            ("trees", _) => (201, json!({"sha": SHA})),
            (_, None) if path.contains("/git/trees/") => {
                let files = crate::demo::published().files.into_iter();
                let paths = files.map(|(path, _)| path).chain([FOLDER.into()]);
                let tree: Vec<Value> = paths.map(|path| json!({"path": path})).collect();
                (200, json!({"tree": tree}))
            }
            (_, None) if path.contains("/contents/") => {
                let mut files = crate::demo::published().files.into_iter();
                let file = files.find(|(name, _)| path.ends_with(&format!("/contents/{name}")));
                let (_, data) = file.unwrap_or_default();
                (200, json!({"content": STANDARD.encode(data)}))
            }
            (_, None) if path.contains("/git/commits/") => (200, json!({"tree": {"sha": SHA}})),
            (_, None) if path.contains("/compare/") => {
                (200, json!({"merge_base_commit": {"sha": SHA}}))
            }
            ("main", None) => (200, json!({"object": {"sha": SHA}})),
            (_, None) => (404, json!({"message": "Not Found"})),
            ("refs", _) => (201, json!({"object": {"sha": SHA}})),
            _ => (201, json!({"sha": SHA})),
        };
        Ok(Reply {
            status,
            body: Zeroizing::new(body.to_string().into_bytes()),
            ..Reply::default()
        })
    }
}
