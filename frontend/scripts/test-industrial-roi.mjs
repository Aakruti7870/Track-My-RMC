import test from "node:test";
import assert from "node:assert/strict";
import { roiEstimate } from "../src/owner/industrialRoi.ts";

test("ROI uses comparison-period volume and common price, preserves negative impact", () => {
  assert.deepEqual(roiEstimate(2,100,10,500),{gross:2000,net:1500,roi:300});
  assert.deepEqual(roiEstimate(-1,100,10,500),{gross:-1000,net:-1500,roi:-300});
  assert.deepEqual(roiEstimate(0,100,10,500),{gross:0,net:-500,roi:-100});
});
test("missing observations or costs do not become zero", () => {
  for (const args of [[null,100,10,500],[2,0,10,500],[2,100,null,500],[2,100,10,0],
    [2,100,10,null],[Infinity,100,10,500],[2,100,-1,500]]) {
    assert.equal(roiEstimate(...args),null);
  }
});
