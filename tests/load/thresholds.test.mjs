import assert from 'node:assert/strict';
import test from 'node:test';
import { passes } from './lib/thresholds.mjs';

test('both results must exist and pass', () => {
  const duration = { values: { 'p(95)': 30 }, thresholds: { 'p(95)<50': { ok: true } } };
  const failures = { values: { rate: 0 }, thresholds: { 'rate<0.01': { ok: true } } };
  assert.equal(passes(duration, failures, 50), true);
  for (const missing of [undefined, {}, {values: duration.values}, {thresholds: failures.thresholds}]) {
    assert.equal(passes(missing, failures, 50), false);
    assert.equal(passes(duration, missing, 50), false);
  }
  failures.thresholds['rate<0.01'].ok = false;
  assert.equal(passes(duration, failures, 50), false);
  failures.thresholds['rate<0.01'].ok = true;
  duration.thresholds['p(95)<50'].ok = false;
  assert.equal(passes(duration, failures, 50), false);
});
