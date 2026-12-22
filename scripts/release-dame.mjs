#!/usr/bin/env node

/**
 * Builds, signs and publishes this fork's macOS app to its GitHub releases,
 * where the built-in updater looks for it.
 * Run: node scripts/release-dame.mjs [--build-only | --sync]. Needs a clean
 * checkout pushed to the `fork` remote, `gh` signed in, and the updater key in
 * ~/.tauri.
 *
 * --sync is the unattended mode install-dame-sync.sh schedules in a checkout of
 * its own: when upstream has moved, it merges upstream under the fork's
 * changes, tests, builds, and only then pushes and publishes. A conflict or a
 * failed test leaves the fork and the installed app as they were.
 *
 * The version exists only in the build, so merging upstream never conflicts
 * on it: upstream 1.13.0 ships as 1.13.1-dame.1, .2, …, which sorts after
 * 1.13.0 and before upstream's next release.
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { readReleaseNotes, updaterMarkdown } from "./release-notes.mjs";

const REPO = "musicbydame/rbxport-dame";
const KEY = join(homedir(), ".tauri", "rbxport-dame.key");
const root = fileURLToPath(new URL("../", import.meta.url));

// Not a plain `v…` tag: sync-version.mjs would take that for an upstream release.
const TAG = "dame-v";

/** The version after the newest published one, and that one's tag if any. */
export function nextRelease(upstream, tags) {
  const [, major, minor, patch] = /^(\d+)\.(\d+)\.(\d+)$/.exec(upstream) ?? [];
  if (patch === undefined) throw new Error(`expected a plain upstream version; got ${upstream}`);
  const prefix = `${major}.${minor}.${Number(patch) + 1}-dame.`;
  const last = Math.max(0, ...tags
    .filter((tag) => tag.startsWith(TAG + prefix))
    .map((tag) => Number(tag.slice(TAG.length + prefix.length))));
  return prefix + (last + 1);
}

/** A commit subject as a release-note line. */
export function change(subject) {
  const [, type, text] = /^(feat|fix)(?:\([^)]*\))?!?:\s*(.+)$/.exec(subject) ?? [];
  return `(${{ feat: "New", fix: "Fixed" }[type] ?? "Improved"}) ${text ?? subject}`;
}

function read(program, args) {
  return execFileSync(program, args, { cwd: root, encoding: "utf8" }).trim();
}

function run(program, args) {
  execFileSync(program, args, { cwd: root, stdio: "inherit" });
}

/** This fork's updater releases, newest first. */
function publishedTags() {
  return JSON.parse(read("gh", ["release", "list", "-R", REPO, "-L", "1000", "--json", "tagName"]))
    .map((release) => release.tagName).filter((tag) => tag.startsWith(TAG));
}

/** The exact commit a release was built from. */
function releaseCommit(tag) {
  return JSON.parse(read("gh", ["release", "view", tag, "-R", REPO, "--json", "targetCommitish"])).targetCommitish;
}

function notify(message) {
  read("osascript", ["-e", "on run argv", "-e", 'display notification (item 1 of argv) with title "rbxport updates"', "-e", "end run", message]);
}

const HELD = join(root, ".git", "dame-sync-held");

/** Runs a step that would only fail again for the same commits, and holds them back if it does. */
function orHold(attempt, problem, step) {
  try {
    step();
  } catch (error) {
    writeFileSync(HELD, attempt);
    notify(`chrisle's update ${problem}. Your version is unchanged.`);
    throw error;
  }
}

/** Puts upstream's new commits under the fork's and tests the result; returns the pair, or null with nothing to do. */
function mergeUpstream() {
  if (!existsSync(join(root, ".git", "dame-sync"))) throw new Error("--sync runs only in the checkout install-dame-sync.sh makes");
  // A build slows the whole machine: never on battery, nor while the app may be playing.
  if (!read("pmset", ["-g", "batt"]).includes("AC Power")) return null;
  if (read("ps", ["-axo", "comm"]).includes("/rbxport.app/Contents/MacOS/rbxport")) return null;

  read("git", ["fetch", "--no-tags", "origin", "main"]);
  read("git", ["fetch", "--no-tags", "fork", "main"]);
  const upstream = read("git", ["rev-parse", "origin/main"]);
  const fork = read("git", ["rev-parse", "fork/main"]);
  // Asks what was published, not what was merged, so a publish that failed is tried again.
  const [latest] = publishedTags();
  if (latest && read("git", ["merge-base", upstream, releaseCommit(latest)]) === upstream) return null;

  const attempt = `${fork} ${upstream}`;
  if (existsSync(HELD) && readFileSync(HELD, "utf8") === attempt) return null;

  run("git", ["checkout", "--force", "--detach", fork]);
  orHold(attempt, "conflicts with your changes", () => run("git", ["merge", "--no-edit", upstream]));
  // Downloads, kept out of the held steps: a lost connection is tried again next hour.
  run("npx", ["--yes", "pnpm@10.17.1", "install", "--frozen-lockfile"]);
  run("cargo", ["fetch", "--locked"]);
  orHold(attempt, "did not pass its tests with your changes", () => {
    run("node_modules/.bin/vitest", ["run", "--maxWorkers=4"]);
    run("cargo", ["test", "--workspace"]);
  });
  return attempt;
}

function main() {
  const buildOnly = process.argv.includes("--build-only");
  const sync = process.argv.includes("--sync");
  if (process.platform !== "darwin" || process.arch !== "arm64") throw new Error("run this on an Apple silicon Mac");

  const attempt = sync ? mergeUpstream() : null;
  if (sync && !attempt) return;

  const config = JSON.parse(readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8"));
  const { pubkey, endpoints } = config.plugins.updater;
  // An upstream merge can put upstream's key or feed back; that build could never update again.
  if (pubkey !== readFileSync(`${KEY}.pub`, "utf8").trim() || !endpoints[0].includes(`/${REPO}/`)) {
    throw new Error("tauri.conf.json does not have this fork's updater key and endpoint");
  }

  const head = read("git", ["rev-parse", "HEAD"]);
  if (!buildOnly && !sync) {
    if (read("git", ["status", "--porcelain"])) throw new Error("commit your changes first");
    read("git", ["fetch", "--no-tags", "fork"]);
    if (!read("git", ["branch", "-r", "--contains", head, "--list", "fork/*"])) throw new Error("push this commit to fork first");
  }

  const releases = publishedTags();
  const version = nextRelease(config.version, releases);
  const tag = TAG + version;

  const since = releases.length ? releaseCommit(releases[0]) : "origin/main";
  const subjects = read("git", ["log", "--first-parent", "--no-merges", "--format=%s", `${since}..${head}`]);
  const entry = {
    version,
    date: new Date().toISOString().slice(0, 10),
    changes: subjects ? subjects.split("\n").map(change) : [`(Improved) Rebuilt on rbxport ${config.version}.`],
  };

  console.log(`Building ${version}`);
  const build = () => execFileSync("node_modules/.bin/tauri", ["build", "--bundles", "app", "--config", JSON.stringify({
    version,
    build: { beforeBuildCommand: "npm run build" },
    // Ad-hoc: Apple silicon will not run an unsigned app, and there is no Developer ID.
    bundle: { macOS: { signingIdentity: "-" } },
  })], {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: readFileSync(KEY, "utf8"), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" },
  });
  if (sync) orHold(attempt, "did not build with your changes", build);
  else build();

  const bundle = join(root, "target/release/bundle/macos/rbxport.app");
  read("codesign", ["--verify", "--deep", "--strict", bundle]);
  const built = read("defaults", ["read", join(bundle, "Contents/Info.plist"), "CFBundleShortVersionString"]);
  if (built !== version) throw new Error(`the build is ${built}, not ${version}`);
  if (read("git", ["rev-parse", "HEAD"]) !== head) throw new Error("HEAD moved during the build");

  const out = mkdtempSync(join(tmpdir(), "rbxport-release-"));
  const archive = join(out, `rbxport-${version}-darwin-aarch64.app.tar.gz`);
  const feed = join(out, "latest.json");
  const notes = join(out, "notes.md");
  copyFileSync(`${bundle}.tar.gz`, archive);
  writeFileSync(notes, updaterMarkdown([entry]));
  writeFileSync(feed, JSON.stringify({
    version,
    pub_date: new Date().toISOString(),
    notes: updaterMarkdown([entry, ...readReleaseNotes(join(root, "release-notes.json"))]),
    platforms: {
      "darwin-aarch64": {
        url: `https://github.com/${REPO}/releases/download/${tag}/${archive.slice(out.length + 1)}`,
        signature: readFileSync(`${bundle}.tar.gz.sig`, "utf8"),
      },
    },
  }, null, 2));
  if (buildOnly) {
    console.log(`Built ${version}, published nothing: ${out}`);
    return;
  }

  // Not forced: if the fork gained commits meanwhile, this fails and the next run starts from them.
  if (sync) run("git", ["push", "fork", `${head}:refs/heads/main`]);

  // gh keeps the release a draft until both files are up, so the feed never names a missing archive.
  execFileSync("gh", ["release", "create", tag, archive, feed, "-R", REPO, "--target", head,
    "--title", `rbxport ${version}`, "--notes-file", notes, "--latest"], { cwd: root, stdio: "inherit" });
  rmSync(out, { recursive: true });
  if (sync) {
    run("cargo", ["clean"]); // 16 GB, for a build that may be weeks from the next
    notify(`${version} is out with chrisle's latest changes. rbxport will update itself.`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main();
  } catch (error) {
    console.error(`release-dame: ${error.message}`);
    process.exitCode = 1;
  }
}
