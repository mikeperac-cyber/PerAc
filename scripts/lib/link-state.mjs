// What is actually at a harness link path? One classifier, no printing.
//
// doctor used to answer this inside inspect(), which also hashed trees and pushed
// messages into module-level arrays, then returned `{ linked }` — too little for its
// caller, which re-stat'ed the path to decide whether to report a missing link.

import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { inside, exists, rel } from "./workspace.mjs";

/** Content hash of a file or a directory tree (names + bytes, sorted). */
export function treeHash(target) {
  const digest = crypto.createHash("sha256");
  const walk = (current) => {
    const stat = fs.statSync(current);
    if (stat.isDirectory()) {
      for (const name of fs.readdirSync(current).sort()) walk(path.join(current, name));
    } else {
      digest.update(path.relative(target, current));
      digest.update(fs.readFileSync(current));
    }
  };
  walk(target);
  return digest.digest("hex");
}

/**
 * Classify a link path against the repo copy it should point at.
 *
 *   { state: "missing" }                          nothing at the link path
 *   { state: "linked", target }                   symlink/junction into the repo
 *   { state: "dangling", target }                 symlink whose target is gone
 *   { state: "foreign", target }                  symlink pointing outside the repo
 *   { state: "orphan" }                           a local copy the repo does not have
 *   { state: "copy", drifted }                    a real copy; drifted = bytes differ
 */
export function linkState(linkPath, repoPath) {
  let stat;
  try {
    stat = fs.lstatSync(linkPath);
  } catch {
    return { state: "missing" };
  }

  if (stat.isSymbolicLink()) {
    let raw;
    try {
      raw = fs.readlinkSync(linkPath);
    } catch {
      return { state: "dangling", target: "(unreadable)" };
    }
    let real;
    try {
      real = fs.realpathSync(linkPath);
    } catch {
      return { state: "dangling", target: raw };
    }
    if (!inside(real)) return { state: "foreign", target: real };
    if (!exists(real)) return { state: "dangling", target: rel(real) };
    return { state: "linked", target: rel(real) };
  }

  if (!exists(repoPath)) return { state: "orphan" };
  return { state: "copy", drifted: treeHash(linkPath) !== treeHash(repoPath) };
}
