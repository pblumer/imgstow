// Starts the S3 test server (crates/storage-s3/examples/s3-test-server.rs,
// built with `cargo build -p imgstow-storage-s3 --features test-server
// --example s3-test-server`) with one bucket holding the files of a folder.
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { join } from 'node:path';
import { repo } from './server';

export const S3_ACCESS_KEY = 'test-access-key';
export const S3_SECRET_KEY = 'test-secret-key-1234567890';

export interface S3Server {
  endpoint: string;
  stop(): Promise<void>;
}

export async function startS3(bucket: string, folder: string): Promise<S3Server> {
  const bin = process.env.IMGSTOW_S3_TEST_SERVER_BIN ?? join(repo, 'target/debug/examples/s3-test-server');
  const child = spawn(bin, [bucket, folder], { stdio: ['pipe', 'pipe', 'pipe'] });
  let stderr = '';
  child.stderr!.on('data', (chunk) => (stderr += chunk));
  const endpoint = await new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`S3 test server did not start: ${stderr}`)), 20_000);
    child.once('exit', (code) => reject(new Error(`S3 test server exited with ${code}: ${stderr}`)));
    createInterface({ input: child.stdout! }).on('line', (line) => {
      const match = /^endpoint=(\S+)$/.exec(line.trim());
      if (match) {
        clearTimeout(timer);
        resolve(match[1]);
      }
    });
  });
  return {
    endpoint,
    async stop() {
      if (child.exitCode === null) {
        const exited = new Promise((r) => child.once('exit', r));
        child.stdin!.end();
        child.kill('SIGTERM');
        await exited;
      }
    },
  };
}
