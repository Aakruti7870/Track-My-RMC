import test from "node:test";
import assert from "node:assert/strict";
import { civilEstimate } from "../src/customer/civilEstimate.ts";
const near = (actual, expected) => assert.ok(Math.abs(actual-expected)<1e-8, `${actual} != ${expected}`);
function estimate(tool, fields) {
  const result = civilEstimate(tool, fields);
  assert.ok("lines" in result, JSON.stringify(result));
  return result.lines.map(line => line.amount);
}
test("steel uses nominal mass and approved cutting length", () => {
  const result = estimate("steel",{diameter:"12",length:"12",count:"100",waste:"5"});
  near(result[0],144/162); near(result[1],1200*144/162); near(result[2],result[1]*1.05);
});
test("masonry deducts openings before purchase allowance", () => {
  const result = estimate("masonry",{length:"5",height:"3",thickness:"200",openings:"2",unitLength:"190",unitWidth:"90",unitHeight:"90",joint:"10",waste:"5"});
  near(result[0],2.6); assert.equal(result[1],1300); assert.equal(result[2],1365);
});
test("earthwork, column formwork, plaster and tiles use stated geometry", () => {
  near(estimate("excavation",{length:"2",width:"3",depth:"1.5",count:"2"})[0],18);
  near(estimate("formwork",{length:"0.3",width:"0.5",height:"3",count:"4"})[0],19.2);
  const plaster=estimate("plaster",{length:"5",height:"3",openings:"2",thickness:"12"});
  near(plaster[0],13); near(plaster[1],0.156);
  assert.deepEqual(estimate("tiles",{length:"5",width:"4",openings:"0",unitLength:"500",unitWidth:"500",waste:"5"}),[20,80,84]);
});
test("rate estimate adds markup on cost, not margin or tax", () => {
  assert.deepEqual(estimate("rate",{material:"4000",labour:"500",equipment:"200",transport:"200",overhead:"100",markup:"10"}),[5000,5500]);
});
test("invalid, missing, negative, fractional counts and extreme inputs are rejected", () => {
  for(const count of ["0","1.5","-1","Infinity","1e3","NaN",""]) {
    assert.ok("error" in civilEstimate("steel",{diameter:"12",length:"12",count,waste:"0"}));
  }
  assert.ok("error" in civilEstimate("steel",{diameter:"12",length:"0",count:"2",waste:"0"}));
  assert.ok("error" in civilEstimate("tiles",{length:"2",width:"2",openings:"5",unitLength:"500",unitWidth:"500",waste:"0"}));
  assert.ok("error" in civilEstimate("excavation",{length:"1000000",width:"1000000",depth:"1000000",count:"1000000"}));
  assert.ok("error" in civilEstimate("steel",{diameter:"12",length:"12",count:"2",waste:"101"}));
});

test("whole unit rounding ignores floating-point noise but rounds genuine fractions up", () => {
  const tiles = {length:"4.2",width:"3",openings:"0",unitLength:"600",unitWidth:"600",waste:"0"};
  assert.deepEqual(estimate("tiles",tiles).slice(1),[35,35]);
  assert.deepEqual(estimate("tiles",{...tiles,length:"4.20001"}).slice(1),[36,36]);
  assert.deepEqual(estimate("tiles",{...tiles,length:"1",width:"1",unitLength:"100",unitWidth:"100",waste:"10"}).slice(1),[100,110]);
  const masonry = {length:"1",height:"1",thickness:"100",openings:"0",unitLength:"100",unitWidth:"100",unitHeight:"100",joint:"0",waste:"10"};
  assert.deepEqual(estimate("masonry",masonry).slice(1),[100,110]);
  assert.deepEqual(estimate("masonry",{...masonry,length:"1.00001",waste:"0"}).slice(1),[101,101]);
});
