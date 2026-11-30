// Checks scripts/claude-px.sh against a fake /health server and a stub `claude`. Nothing here
// starts a real Claude Code session or the real proxy.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { execFile } from 'node:child_process';
import { mkdtempSync, writeFileSync, chmodSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = join(dirname(fileURLToPath(import.meta.url)), '..', 'scripts', 'claude-px.sh');

// A stub `claude` that reports how it was started.
const stubDir = mkdtempSync(join(tmpdir(), 'claude-px-test-'));
writeFileSync(
  join(stubDir, 'claude'),
  '#!/bin/sh\necho "stub claude: base=$ANTHROPIC_BASE_URL args=$*"\n',
);
chmodSync(join(stubDir, 'claude'), 0o755);

function run(url, args = []) {
  return new Promise((resolve) => {
    execFile(
      '/bin/sh',
      [script, ...args],
      { env: { ...process.env, PATH: `${stubDir}:${process.env.PATH}`, CLAUDE_PX_URL: url } },
      (error, stdout, stderr) => resolve({ code: error ? error.code : 0, stdout, stderr }),
    );
  });
}

function healthServer(status) {
  return new Promise((resolve) => {
    const server = createServer((req, res) => {
      res.writeHead(req.url === '/health' ? status : 404);
      res.end('{}');
    });
    server.listen(0, '127.0.0.1', () => resolve(server));
  });
}

test('starts claude through the proxy when /health is 200, passing arguments on', async () => {
  const server = await healthServer(200);
  const url = `http://127.0.0.1:${server.address().port}`;
  const result = await run(url, ['--model', 'bl/qwen3.8-max']);
  server.close();
  assert.equal(result.code, 0);
  assert.equal(result.stdout.trim(), `stub claude: base=${url} args=--model bl/qwen3.8-max`);
});

test('refuses to start when the proxy reports an invalid config', async () => {
  const server = await healthServer(503);
  const result = await run(`http://127.0.0.1:${server.address().port}`);
  server.close();
  assert.equal(result.code, 1);
  assert.match(result.stderr, /config is invalid.*cc-local-proxy check/);
  assert.equal(result.stdout, '', 'claude must not have been started');
});

test('refuses to start when nothing is listening', async () => {
  const server = await healthServer(200);
  const url = `http://127.0.0.1:${server.address().port}`;
  server.close();
  await new Promise((r) => setTimeout(r, 50));
  const result = await run(url);
  assert.equal(result.code, 1);
  assert.match(result.stderr, /isn't answering/);
  assert.match(result.stderr, /launchctl kickstart/);
  assert.equal(result.stdout, '', 'claude must not have been started');
});
