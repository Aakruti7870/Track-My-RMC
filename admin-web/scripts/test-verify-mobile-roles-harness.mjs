import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { spawn } from 'node:child_process';
import {
  buildExpoEnv,
  cleanupChildren,
  isDiagnosticLine,
  killChildTree,
  positiveTimeoutMs,
  ready,
  sanitizeFailureMessage,
} from './lib/mobile-roles-harness.mjs';

test('positiveTimeoutMs accepts valid timeouts >= 5000 and falls back otherwise', () => {
  assert.equal(positiveTimeoutMs('12000', 180000), 12000);
  assert.equal(positiveTimeoutMs(5000, 180000), 5000);
  assert.equal(positiveTimeoutMs('4999', 180000), 180000);
  assert.equal(positiveTimeoutMs(undefined, 240000), 240000);
  assert.equal(positiveTimeoutMs('not-a-number', 240000), 240000);
});

test('buildExpoEnv forwards only non-secret Metro environment variables', () => {
  const env = buildExpoEnv({
    PATH: '/usr/bin',
    HOME: '/home/test',
    TMPDIR: '/tmp',
    JWT_SECRET: 'super-secret-jwt',
    OTP_PEPPER: 'super-secret-otp',
    DATABASE_URL: 'postgres://user:pass@localhost/db',
    __UNSAFE_EXPO_HOME_DIRECTORY: '/tmp/expo-home',
  });
  assert.deepEqual(env, {
    PATH: '/usr/bin',
    HOME: '/home/test',
    TMPDIR: '/tmp',
    CI: 'true',
    EXPO_OFFLINE: '1',
    EXPO_NO_TELEMETRY: '1',
    EXPO_PUBLIC_BACKEND_URL: 'http://127.0.0.1:8301',
    EXPO_PUBLIC_CROSS_ORIGIN_COOKIES: 'true',
    __UNSAFE_EXPO_HOME_DIRECTORY: '/tmp/expo-home',
  });
  assert.equal('JWT_SECRET' in env, false);
  assert.equal('OTP_PEPPER' in env, false);
  assert.equal('DATABASE_URL' in env, false);
});

test('ready handles cold retries before returning ok', async () => {
  const child = { exitCode: null, signalCode: null };
  let calls = 0;
  await ready('http://127.0.0.1:8081', child, {
    label: 'Expo dev server',
    requestTimeoutMs: 1000,
    deadlineMs: 5000,
    pollIntervalMs: 10,
    fetchImpl: async () => {
      calls += 1;
      if (calls < 3) return { ok: false, status: 503 };
      return { ok: true, status: 200 };
    },
  });
  assert.equal(calls, 3);
});

test('ready fails fast if child process exits before becoming healthy', async () => {
  const child = { exitCode: 1, signalCode: null };
  await assert.rejects(
    ready('http://127.0.0.1:8301/health', child, {
      label: 'API fixture',
      deadlineMs: 5000,
      pollIntervalMs: 10,
      fetchImpl: async () => ({ ok: false, status: 503 }),
    }),
    /API fixture stopped unexpectedly \(code=1, signal=null\)/,
  );
});

test('ready fails cleanly when deadline expires on stalled server', async () => {
  const child = { exitCode: null, signalCode: null };
  await assert.rejects(
    ready('http://127.0.0.1:8081', child, {
      label: 'Expo dev server',
      requestTimeoutMs: 25,
      deadlineMs: 60,
      pollIntervalMs: 10,
      fetchImpl: async () => {
        const err = new Error('connect ECONNREFUSED');
        err.cause = { code: 'ECONNREFUSED' };
        throw err;
      },
    }),
    /Expo dev server startup deadline exceeded \(ECONNREFUSED\)/,
  );
});

test('sanitizeFailureMessage avoids leaking Playwright fill values or secrets', () => {
  assert.equal(
    sanitizeFailureMessage(new Error('strict mode violation with secret OTP 123456')),
    'Ambiguous locator',
  );
  assert.equal(
    sanitizeFailureMessage(new Error('Timeout 60000ms exceeded filling totp 999111')),
    'Timeout',
  );
  assert.equal(
    sanitizeFailureMessage(new Error('expect(received).toBe("secret-token")')),
    'Assertion or runtime failure',
  );
});

test('isDiagnosticLine accepts only structured CI-FIXTURE diagnostics', () => {
  assert.equal(isDiagnosticLine('  CI-FIXTURE: ready port=8301  '), true);
  assert.equal(isDiagnosticLine('otp=123456'), false);
  assert.equal(isDiagnosticLine('CI-FIXTURE: token=abc;rm'), false);
});

test('killChildTree escalates from SIGTERM to SIGKILL for stubborn process group', async () => {
  const child = new EventEmitter();
  child.pid = 42424;
  child.exitCode = null;
  child.signalCode = null;
  const signals = [];
  child.kill = sig => signals.push(['direct', sig]);
  await killChildTree(child, {
    platform: 'linux',
    graceMs: 25,
    kill: (pid, sig) => signals.push([pid, sig]),
  });
  assert.deepEqual(signals, [
    [-42424, 'SIGTERM'],
    [-42424, 'SIGKILL'],
  ]);
});

test('cleanupChildren terminates spawned detached process groups without leaving orphans', async () => {
  const parent = spawn(
    process.execPath,
    ['-e', 'const { spawn } = require("child_process"); spawn(process.execPath, ["-e", "setInterval(()=>{},1000)"], { stdio: "ignore" }); setInterval(()=>{},1000);'],
    { detached: process.platform !== 'win32', stdio: 'ignore' },
  );
  await new Promise(resolve => setTimeout(resolve, 150));
  assert.equal(parent.exitCode, null);
  await cleanupChildren([parent], { graceMs: 300 });
  assert.ok(parent.exitCode !== null || parent.signalCode !== null);
});
