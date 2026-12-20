//! S3 test server for the browser end-to-end tests (feature `test-server`):
//! `s3-test-server <bucket> <folder>` serves an empty S3 store on a free local
//! port, creates the bucket, uploads every file below the folder with its
//! relative path as key, prints `endpoint=http://127.0.0.1:<port>` and runs
//! until its standard input closes. Never part of a release.

use imgstow_storage_s3::testing::TestServer;
use std::path::Path;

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

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(bucket), Some(folder)) = (args.next(), args.next()) else {
        eprintln!("usage: s3-test-server <bucket> <folder>");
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
