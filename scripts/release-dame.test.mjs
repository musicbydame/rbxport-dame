import assert from "node:assert/strict";
import test from "node:test";
import { change, nextRelease } from "./release-dame.mjs";

test("numbers fork releases within one upstream version", () => {
  assert.equal(nextRelease("1.13.0", []), "1.13.1-dame.1");
  assert.equal(nextRelease("1.13.0", ["dame-v1.13.1-dame.9", "dame-v1.13.1-dame.10", "v1.11.0-dame.1"]), "1.13.1-dame.11");
  assert.equal(nextRelease("1.14.0", ["dame-v1.13.1-dame.10"]), "1.14.1-dame.1");
  assert.throws(() => nextRelease("1.13.1-dame.1", []));
});

test("turns commit subjects into release notes", () => {
  assert.equal(change("fix(key): favor the root"), "(Fixed) favor the root");
  assert.equal(change("feat: add x"), "(New) add x");
  assert.equal(change("player: drag the BPM"), "(Improved) player: drag the BPM");
});
