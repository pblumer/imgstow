//! S3 test server (feature `test-server`). Never part of a release.
//!
//! `s3-test-server <bucket> <folder>`, for the browser end-to-end tests,
//! serves an empty S3 store on a free local port, creates the bucket, uploads
//! every file below the folder with its relative path as key, prints
//! `endpoint=http://127.0.0.1:<port>` and runs until its standard input
//! closes.
//!
//! `s3-test-server serve`, the provided storage of the cloud Compose profile
//! (ADR 0065, 0067), runs until it is stopped and is set up from the
//! environment:
//! - `S3_TEST_BIND`: address to listen on (default `0.0.0.0:9000`);
//! - `S3_TEST_DATA`: the folder that keeps the buckets;
//! - `S3_TEST_BUCKETS`: buckets to create, separated by commas;
//! - `S3_TEST_KEYS`: a file with one key per line,
//!   `<access key> <secret key> <prefix>`; each key reaches only its prefix,
//!   as a provider's access policy limits it. The file is read again when it
//!   changes, so keys for new tenants need no restart; until it exists, no
//!   key is accepted.

use imgstow_storage_s3::testing::{KeyStore, ServerOptions, TestKey, TestServer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn files(dir: &Path, base: &Path, out: &mut Vec<(String, std::path::PathBuf)>) {
    for entry in std::fs::read_dir(dir).expect("folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, base, out);
        } else {
            let key = path
                .strip_prefix(base)
                .expect("below the folder")
                .to_string_lossy()
                .replace('\\', "/");
            out.push((key, path));
        }
    }
}

/// Reads the keys file: `<access key> <secret key> <prefix>` per line,
/// blank lines and lines starting with `#` ignored.
fn read_keys(text: &str) -> Result<HashMap<String, TestKey>, String> {
    let mut keys = HashMap::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [access, secret, prefix] = fields[..] else {
            return Err(format!(
                "line {}: expected `<access key> <secret key> <prefix>`",
                number + 1
            ));
        };
        if secret.len() < 16 {
            return Err(format!(
                "line {}: the secret key needs at least 16 characters",
                number + 1
            ));
        }
        let prefix = prefix.trim_matches('/');
        if prefix.is_empty() {
            return Err(format!("line {}: every key needs a prefix", number + 1));
        }
        keys.insert(
            access.to_owned(),
            TestKey {
                secret: secret.to_owned(),
                prefix: Some(format!("{prefix}/")),
            },
        );
    }
    Ok(keys)
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn fail(message: &str) -> ! {
    eprintln!("s3-test-server: {message}");
    std::process::exit(2);
}

#[cfg(unix)]
async fn terminated() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .unwrap_or_else(|e| fail(&format!("cannot wait for signals: {e}")));
    terminate.recv().await;
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending::<()>().await;
}

async fn serve() {
    let bind = env("S3_TEST_BIND")
        .unwrap_or_else(|| "0.0.0.0:9000".into())
        .parse()
        .unwrap_or_else(|_| fail("S3_TEST_BIND is not an address like 0.0.0.0:9000"));
    let data = PathBuf::from(env("S3_TEST_DATA").unwrap_or_else(|| fail("set S3_TEST_DATA")));
    let keys_file = PathBuf::from(env("S3_TEST_KEYS").unwrap_or_else(|| fail("set S3_TEST_KEYS")));
    std::fs::create_dir_all(&data).unwrap_or_else(|e| fail(&format!("cannot create {}: {e}", data.display())));
    // A key of this process only, to create the buckets; the first reading
    // of the keys file replaces it.
    let store = KeyStore::default();
    let internal = format!("internal-{:016x}", rand::random::<u64>());
    let secret = format!("{:032x}", rand::random::<u128>());
    store.insert(
        &internal,
        TestKey {
            secret: secret.clone(),
            prefix: None,
        },
    );
    let server = TestServer::start_with(ServerOptions {
        bind,
        dir: Some(data.clone()),
        keys: store.clone(),
    })
    .await
    .unwrap_or_else(|e| fail(&format!("cannot listen on {bind}: {e}")));
    let client = server.client_as(&internal, &secret);
    for bucket in env("S3_TEST_BUCKETS").unwrap_or_default().split(',') {
        let bucket = bucket.trim();
        if bucket.is_empty() || data.join(bucket).is_dir() {
            continue;
        }
        if let Err(e) = client.create_bucket().bucket(bucket).send().await {
            fail(&format!("cannot create the bucket {bucket}: {e:?}"));
        }
    }
    let mut last: Option<String> = None;
    let reload = async {
        loop {
            match std::fs::read_to_string(&keys_file) {
                Ok(text) if last.as_deref() != Some(text.as_str()) => match read_keys(&text) {
                    Ok(keys) => {
                        println!("{} keys", keys.len());
                        store.replace(keys);
                        last = Some(text);
                    }
                    // A broken file keeps the keys as they were.
                    Err(e) => eprintln!("s3-test-server: {}: {e}", keys_file.display()),
                },
                Ok(_) => {}
                // No keys yet: nobody gets in until the file is written.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && last.is_none() => {
                    store.replace(HashMap::new());
                }
                Err(e) => eprintln!("s3-test-server: cannot read {}: {e}", keys_file.display()),
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    };
    println!("listening on {}", server.addr);
    tokio::select! {
        () = reload => {}
        _ = tokio::signal::ctrl_c() => {}
        () = terminated() => {}
    }
    drop(server);
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if first.as_deref() == Some("serve") {
        serve().await;
        return;
    }
    let (Some(bucket), Some(folder)) = (first, args.next()) else {
        eprintln!("usage: s3-test-server <bucket> <folder> | s3-test-server serve");
        std::process::exit(2);
    };
    let server = TestServer::start().await;
    server.create_bucket(&bucket).await;
    let mut list = Vec::new();
    files(Path::new(&folder), Path::new(&folder), &mut list);
    for (key, path) in list {
        server.put(&bucket, &key, &std::fs::read(path).expect("file")).await;
    }
    println!("endpoint={}", server.endpoint());
    // Runs until the test closes standard input (or ends the process).
    let _ = tokio::task::spawn_blocking(|| std::io::copy(&mut std::io::stdin(), &mut std::io::sink())).await;
    drop(server);
}
