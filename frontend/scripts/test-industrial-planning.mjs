import test from "node:test";
import assert from "node:assert/strict";
import { estimatedMargin, estimatedMaterialCarbon } from "../src/owner/industrialPlanning.ts";

test("margin uses selling price as denominator and retains losses", () => {
  assert.deepEqual(estimatedMargin(4000, 5000), { amount: 1000, percent: 20 });
  assert.deepEqual(estimatedMargin(5000, 4000), { amount: -1000, percent: -25 });
  for (const pair of [[null,5000],[5000,0],[-1,5000],[Infinity,5000],[5000,NaN]]) {
    assert.equal(estimatedMargin(...pair), null);
  }
});

test("material carbon uses matching units and documented factors; no missing value is zero", () => {
  const complete = [{quantity:300,factor:0.8,source:"synthetic factor A"},{quantity:150,factor:0.01,source:"synthetic factor B"}];
  assert.equal(estimatedMaterialCarbon(complete), 241.5);
  assert.equal(estimatedMaterialCarbon([{quantity:10,factor:0,source:"synthetic zero factor"}]),0);
  for (const invalid of [
    [], [{quantity:1,factor:null,source:"ref"}],
    [{quantity:1,factor:1,source:" "}], [{quantity:0,factor:1,source:"ref"}],
    [{quantity:1,factor:-1,source:"ref"}], [{quantity:null,factor:1,source:"ref"}],
    [{quantity:Number.MAX_VALUE,factor:2,source:"ref"}],
  ]) assert.equal(estimatedMaterialCarbon(invalid),null);
});
