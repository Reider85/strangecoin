// Opt-in browser e2e entry point (ADR-0036 Amendment C). No side effects
// unless STRANGECOIN_WEB_E2E=1; recorded mode needs no node binary.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { connect, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

if (process.env.STRANGECOIN_WEB_E2E !== '1') {
  console.log('STRANGECOIN_WEB_E2E is not 1 — skipping browser e2e (opt-in harness).');
  process.exit(0);
}

const mode = process.env.STRANGECOIN_WEB_E2E_MODE ?? 'recorded';
if (mode !== 'recorded' && mode !== 'devnet') {
  console.error(`Unknown STRANGECOIN_WEB_E2E_MODE=${mode} (expected recorded|devnet).`);
  process.exit(2);
}

const children = [];
let dataDir = null;

function freePort() {
  return new Promise((resolvePort, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolvePort(port));
    });
  });
}

async function waitPort(port, label, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    // Probe with a client connect: binding a server here would succeed while
    // the target is still starting and hide the race (BF-S4-P06).
    const ready = await new Promise((done) => {
      const socket = connect({ host: '127.0.0.1', port });
      const finish = (value) => {
        socket.destroy();
        done(value);
      };
      socket.once('connect', () => finish(true));
      socket.once('error', () => finish(false));
      socket.setTimeout(500, () => finish(false));
    });
    if (ready) return;
    await sleep(200);
  }
  throw new Error(`${label} did not listen on 127.0.0.1:${port}`);
}

function track(command, args, env) {
  const child = spawn(command, args, { stdio: 'inherit', env });
  children.push(child);
  return child;
}

async function main() {
  const webPort = Number(process.env.STRANGECOIN_WEB_PORT ?? (await freePort()));
  const explorerPort = Number(process.env.STRANGECOIN_EXPLORER_PORT ?? (await freePort()));
  const env = { ...process.env, STRANGECOIN_WEB_PORT: String(webPort), STRANGECOIN_EXPLORER_PORT: String(explorerPort), STRANGECOIN_WEB_E2E_MODE: mode };

  if (mode === 'devnet') {
    const bin = process.env.STRANGECOIN_BIN;
    if (!bin || !existsSync(bin)) {
      throw new Error('devnet mode requires STRANGECOIN_BIN (build with --features explorer).');
    }
    dataDir = mkdtempSync(join(tmpdir(), 'strangecoin-web-e2e-'));
    const rpcPort = await freePort();
    const wsPort = await freePort();
    track(bin, [
      'devnet', 'start',
      '--data-dir', dataDir,
      '--rpc-port', String(rpcPort),
      '--ws-port', String(wsPort),
      '--explorer-port', String(explorerPort),
    ], env);
    await waitPort(rpcPort, 'devnet RPC');
    await waitPort(explorerPort, 'devnet explorer');
  }

  // Spawn Vite/Playwright as direct node processes: on Windows an npm.cmd
  // wrapper cannot be killed reliably and would keep the harness alive.
  const vite = resolve('node_modules/vite/bin/vite.js');
  track(process.execPath, [vite, 'preview', '--host', '127.0.0.1', '--port', String(webPort), '--strictPort'], env);
  await waitPort(webPort, 'SPA preview');

  const cli = resolve('node_modules/playwright/cli.js');
  const testProcess = track(process.execPath, [cli, 'test'], env);
  const code = await new Promise((done) => {
    testProcess.once('exit', (exitCode, signal) => done(signal ? 1 : (exitCode ?? 1)));
  });
  cleanup();
  process.exit(code);
}

function cleanup() {
  for (const child of children) {
    if (!child.killed) child.kill('SIGTERM');
  }
  if (dataDir) rmSync(dataDir, { recursive: true, force: true });
}

process.on('exit', cleanup);
process.on('SIGINT', () => { cleanup(); process.exit(130); });

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
  cleanup();
});
