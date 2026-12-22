//! The desktop's check of a server (API-04, ADR 0059) against real servers:
//! built-in TLS with the test-only authority, an untrusted certificate,
//! plain HTTP on loopback, something that is not imgstow, an incompatible
//! API and an address where nothing answers.

use axum::Router;
use axum::routing::get;
use imgstow_api::AccessKey;
use imgstow_application::FolderPolicy;
use imgstow_server::probe::{ProbeError, ServerAddress, probe};
use imgstow_server::{EndpointPolicy, HostAuth, HostOptions, Limits, PublicAddress, Remote, RunningHost, TlsFiles};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn test_authority() -> Vec<CertificateDer<'static>> {
    CertificateDer::pem_file_iter(fixtures().join("test-only-ca.pem"))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

async fn host(data: &Path, tls: bool) -> RunningHost {
    let remote = tls.then(|| Remote {
        public_address: PublicAddress::parse("https://photos.example").unwrap(),
        tls: Some(TlsFiles {
            cert: fixtures().join("test-only-cert.pem"),
            key: fixtures().join("test-only-key.pem"),
        }),
        trusted_proxies: Vec::new(),
        request_limit: Some(imgstow_server::RequestLimit::DEFAULT),
    });
    imgstow_server::start(
        HostOptions {
            data_dir: data.to_path_buf(),
            bind: ([127, 0, 0, 1], 0).into(),
            remote,
            folder_policy: FolderPolicy::AllowList(vec![data.to_path_buf()]),
            backup_roots: Vec::new(),
            tools_dir: None,
            auth: HostAuth::Accounts {
                setup_token: Some(AccessKey::generate()),
            },
            limits: Limits::default(),
            s3_endpoints: EndpointPolicy::default(),
            database_url: None,
        },
        std::future::pending(),
    )
    .await
    .unwrap()
}

/// A router on loopback that answers `/api/v1/health` with `body`.
async fn fake(body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = Router::new().route("/api/v1/health", get(move || async move { body }));
    tokio::spawn(async move { axum::serve(listener, router).await });
    format!("http://{addr}")
}

#[tokio::test]
async fn a_server_with_a_trusted_certificate_is_accepted() {
    let data = tempfile::tempdir().unwrap();
    let host = host(data.path(), true).await;
    let address = ServerAddress::parse(&format!("https://localhost:{}", host.addr.port())).unwrap();

    let info = probe(&address, &test_authority()).await.unwrap();
    assert_eq!(info.api_versions, vec!["1".to_owned()]);
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));

    // Without the test authority the certificate is not trusted.
    match probe(&address, &[]).await {
        Err(ProbeError::Certificate(_)) => {}
        other => panic!("expected a certificate error, got {other:?}"),
    }
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_server_on_this_machine_may_use_http() {
    let data = tempfile::tempdir().unwrap();
    let host = host(data.path(), false).await;
    let address = ServerAddress::parse(&host.base_url()).unwrap();
    let info = probe(&address, &[]).await.unwrap();
    assert!(info.api_revision >= 1);
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn other_services_and_other_apis_are_refused_plainly() {
    let other = ServerAddress::parse(&fake("<html>router login</html>").await).unwrap();
    assert_eq!(probe(&other, &[]).await, Err(ProbeError::NotImgstow));

    let newer = ServerAddress::parse(
        &fake(r#"{"status":"ok","version":"9.0.0","api_version":"2","api_versions":["2"],"api_revision":1}"#).await,
    )
    .unwrap();
    let refused = probe(&newer, &[]).await.unwrap_err();
    assert!(matches!(refused, ProbeError::Incompatible { .. }));
    assert!(refused.to_string().contains("update the older of the two"), "{refused}");

    // A port where nothing listens.
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let nobody = ServerAddress::parse(&format!("http://{free}")).unwrap();
    assert!(matches!(probe(&nobody, &[]).await, Err(ProbeError::Unreachable(_))));
}
