// Create one link at a harness path — the one place that tries symlink, then hardlink,
// then copy.
//
// link.mjs had this inline. doctor.mjs can repair an identical copy or a dangling link,
// and a second copy of the symlink/hardlink/copy ladder would drift from the first, so
// both call this. Windows: junctions for directories need no elevation.

import fs from "node:fs";
import path from "node:path";
import { exists } from "./workspace.mjs";

/** Link, hardlink or copy `src` to `dest`. Returns "symlink", "hardlink" or "copy". */
export function linkOne({ src, dest, dir, force = false }) {
  if (exists(dest)) {
    if (force && fs.lstatSync(dest).isSymbolicLink()) {
      fs.unlinkSync(dest);
    } else {
      return "skip (exists)";
    }
  }
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  try {
    fs.symlinkSync(src, dest, dir ? "junction" : "file");
    return "symlink";
  } catch {
    if (!dir) {
      try {
        fs.linkSync(src, dest);
        return "hardlink";
      } catch {
        /* fall through to copy */
      }
    }
    fs.cpSync(src, dest, { recursive: true });
    return "copy";
  }
}
