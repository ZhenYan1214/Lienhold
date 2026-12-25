// Fails if English and Chinese do not have the same texts with the same blanks to fill in.
import { copyFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
const copy = join(tmpdir(), "lienhold-text.mjs");
copyFileSync(new URL("../web/text.js", import.meta.url), copy);
const { T } = await import(pathToFileURL(copy));
let bad = 0;
const compare = (a, b, path) => {
  for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
    const [x, y] = [a[k], b[k]];
    if (typeof x !== typeof y || (typeof x === "function" && x.length !== y.length)) {
      console.log(`${path}${k} differs`);
      bad++;
    } else if (x && typeof x === "object") compare(x, y, `${path}${k}.`);
  }
};
compare(T.en, T.zh, "");
process.exit(bad ? 1 : 0);
