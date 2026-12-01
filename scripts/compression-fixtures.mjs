import { createHash } from 'node:crypto';

export const sha256 = (data) => createHash('sha256').update(data).digest('hex');

export function fixtures() {
  const logs = Array.from({ length: 600 }, (_, i) => `2026-11-07T00:00:00Z INFO worker=${i} heartbeat ok`);
  logs.splice(301, 0, '2026-11-07T00:00:01Z INFO order=order-017 retry_allowed=false latency_ms=481');
  const records = Array.from({ length: 180 }, (_, i) => ({ id: `job-${i}`, enabled: true, timeoutMs: 30, message: 'ordinary background work'.repeat(4) }));
  records[87] = { id: 'job-87', enabled: false, timeoutMs: 913, message: 'must not retry' };
  const tests = ['running 100 tests', ...Array.from({ length: 99 }, (_, i) => `test suite::case_${i} ... ok`), 'test suite::case_99 ... FAILED', '', 'failures:', '', '---- suite::case_99 stdout ----', "assertion failed: ERR-B17 expected false, got true", '', 'failures:', '    suite::case_99', '', 'test result: FAILED. 99 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s'];
  return [
    { id: 'log-info', kind: 'log', text: `${logs.join('\n')}\n`, query: 'Return JSON with the special order identifier, retryAllowed boolean and latencyMs number. Preserve the explicit negation.', expected: { order: 'order-017', retryAllowed: false, latencyMs: 481 }, markers: ['order-017', 'false', '481'] },
    { id: 'json-disabled', kind: 'json', text: JSON.stringify({ jobs: records }, null, 2), query: 'Return JSON for job-87 with id, enabled boolean and timeoutMs number.', expected: { id: 'job-87', enabled: false, timeoutMs: 913 }, markers: ['job-87', 'false', '913'] },
    { id: 'cargo-failure', kind: 'test', format: 'cargo-test', text: `${tests.join('\n')}\n`, query: 'Return JSON with failed (number of failed tests in the source summary), test (failing test name), error (exact error identifier). Do not count duplicate listings as separate failures.', expected: { failed: 1, test: 'suite::case_99', error: 'ERR-B17' }, markers: ['1 failed', 'suite::case_99', 'ERR-B17'] },
    { id: 'tiny-control', kind: 'log', text: 'INFO source=control enabled=false units=ms value=7\n', query: 'Return JSON with source, enabled boolean, units and value number.', expected: { source: 'control', enabled: false, units: 'ms', value: 7 }, markers: ['control', 'false', 'ms', '7'] },
  ];
}

export function fixtureManifest() {
  return fixtures().map(({ text, ...item }) => ({ ...item, bytes: Buffer.byteLength(text), inputSha256: sha256(text), oracleSha256: sha256(JSON.stringify(item.expected)) }));
}
