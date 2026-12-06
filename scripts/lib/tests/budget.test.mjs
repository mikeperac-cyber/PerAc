import test from "node:test";
import assert from "node:assert/strict";
import { measure, forProfile, carried, total, collisions, byProfile } from "../budget.mjs";

test("measure prices every skill and agent, and the total is their sum", () => {
  const all = measure();
  assert.ok(all.length > 0);
  for (const asset of all) {
    assert.ok(["skill", "agent"].includes(asset.type), asset.path);
    assert.ok(asset.tokens > 0, `${asset.path} costs something`);
  }
  assert.equal(total(all), all.reduce((sum, asset) => sum + asset.tokens, 0));
});

test("a profile loads no more than everything, and a deprecated asset is free", () => {
  const all = measure();
  const build = forProfile(all, "build");
  assert.ok(build.length <= all.length);
  assert.ok(total(carried(build)) <= total(carried(all)));
  const retired = [{ path: "skills/x", tokens: 40, status: "deprecated" }, { path: "skills/y", tokens: 10, status: "active" }];
  assert.equal(total(carried(retired)), 10);
  assert.throws(() => forProfile(all, "no-such-profile"), /no profile/);
});

test("byProfile reports every profile with its asset count", () => {
  const profiles = byProfile(measure());
  assert.ok(profiles.some((entry) => entry.profile === "build"));
  for (const entry of profiles) assert.ok(entry.assets >= 0 && entry.tokens >= 0);
});

test("collisions finds near-duplicate descriptions and leaves distinct ones alone", () => {
  const list = [
    { path: "skills/a", description: "Use when reviewing a diff before merge for correctness problems." },
    { path: "skills/b", description: "Use when reviewing a diff before merge for correctness issues." },
    { path: "skills/c", description: "Use when painting a fence in the garden." },
  ];
  const pairs = collisions(list, 0.5);
  assert.equal(pairs.length, 1);
  assert.deepEqual([pairs[0].a, pairs[0].b], ["skills/a", "skills/b"]);
  assert.deepEqual(collisions(list, 1), [], "only identical descriptions reach 1.0");
});
