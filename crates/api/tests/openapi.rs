//! Schema drift check: the committed `docs/api/openapi.json` must equal the
//! document generated from the code. After an intended API change run
//! `IMGSTOW_UPDATE_OPENAPI=1 cargo test -p imgstow-api --test openapi` and
//! commit the updated file.

use imgstow_api::ApiDoc;
use std::path::PathBuf;
use utoipa::OpenApi;

#[test]
fn committed_openapi_document_matches_the_code() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/openapi.json");
    let generated = ApiDoc::openapi().to_pretty_json().unwrap() + "\n";
    if std::env::var_os("IMGSTOW_UPDATE_OPENAPI").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == generated,
        "docs/api/openapi.json is out of date; run IMGSTOW_UPDATE_OPENAPI=1 cargo test -p imgstow-api --test openapi"
    );
}

#[test]
fn every_protected_operation_declares_the_session_scheme() {
    let doc = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let public = [
        "/api/v1/health",
        "/api/v1/session",
        "/api/v1/setup",
        "/api/v1/shared/session",
    ];
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let secured = op.get("security").is_some();
            assert_eq!(
                secured,
                !public.contains(&path.as_str()),
                "{method} {path}: security declaration does not match the router"
            );
        }
    }
}

/// Every protected operation has an access rule, and every rule belongs to a
/// documented operation (ADR 0055): a new route cannot be missed.
#[test]
fn every_protected_operation_has_an_access_rule() {
    let doc = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let mut documented = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            // Visitors of share links have no session and no rules (ADR 0057).
            let signed_in = op["security"]
                .as_array()
                .is_some_and(|s| s.iter().any(|r| r.get("session").is_some()));
            if !signed_in {
                continue;
            }
            let method = method.to_uppercase();
            let path = path.trim_start_matches("/api/v1").to_owned();
            assert!(
                imgstow_api::authz::rule_for(&method, &path).is_some(),
                "{method} {path} has no access rule"
            );
            documented.push((method, path));
        }
    }
    for (method, path, _) in imgstow_api::authz::RULES {
        assert!(
            documented.iter().any(|(m, p)| m == method && p == path),
            "the rule for {method} {path} matches no documented operation"
        );
    }
}
