//! The test server's prefix-limited keys (ADR 0065) behave as a provider's
//! access policy: a key reaches and lists only below its prefix.

use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::primitives::ByteStream;
use aws_smithy_http_client::tls;
use imgstow_storage_s3::testing::TestServer;

fn client(server: &TestServer, key: &str, secret: &str) -> Client {
    let config = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("us-east-1"))
        .credentials_provider(Credentials::new(key, secret, None, None, "test"))
        .endpoint_url(server.endpoint())
        .force_path_style(true)
        .request_checksum_calculation(aws_sdk_s3::config::RequestChecksumCalculation::WhenRequired)
        .http_client(
            aws_smithy_http_client::Builder::new()
                .tls_provider(tls::Provider::Rustls(tls::rustls_provider::CryptoMode::Ring))
                .build_https(),
        )
        .build();
    Client::from_conf(config)
}

#[tokio::test]
async fn a_key_reaches_only_its_prefix() {
    let server = TestServer::start_with_keys(&[("anna-key", "anna-secret-0123456789", "tenants/anna/")]).await;
    server.create_bucket("provided").await;
    server.put("provided", "tenants/ben/secret.jpg", b"ben").await;
    let anna = client(&server, "anna-key", "anna-secret-0123456789");

    let put = |key: &'static str| {
        anna.put_object()
            .bucket("provided")
            .key(key)
            .body(ByteStream::from_static(b"anna"))
            .send()
    };
    put("tenants/anna/a.jpg").await.map_err(|e| format!("{e:?}")).unwrap();
    assert!(put("tenants/ben/a.jpg").await.is_err());
    assert!(put("tenants/annabel/a.jpg").await.is_err());

    let list = |prefix: Option<&'static str>| {
        let mut request = anna.list_objects_v2().bucket("provided");
        if let Some(p) = prefix {
            request = request.prefix(p);
        }
        request.send()
    };
    let mine = list(Some("tenants/anna/")).await.unwrap();
    assert_eq!(mine.key_count(), Some(1));
    assert!(list(Some("tenants/ben/")).await.is_err());
    assert!(list(Some("tenants/")).await.is_err());
    assert!(list(None).await.is_err());
    assert!(
        anna.get_object()
            .bucket("provided")
            .key("tenants/ben/secret.jpg")
            .send()
            .await
            .is_err()
    );
    assert!(
        anna.delete_object()
            .bucket("provided")
            .key("tenants/ben/secret.jpg")
            .send()
            .await
            .is_err()
    );
    assert!(anna.list_buckets().send().await.is_err());
    // The full test key still reaches everything.
    let all = server
        .client()
        .list_objects_v2()
        .bucket("provided")
        .send()
        .await
        .unwrap();
    assert_eq!(all.key_count(), Some(2));
}
