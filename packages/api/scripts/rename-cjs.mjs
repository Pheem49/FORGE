import fs from "node:fs";
import path from "node:path";

const cjsDir = path.resolve("dist/cjs");
for (const entry of fs.readdirSync(cjsDir)) {
  if (!entry.endsWith(".js")) continue;
  const srcPath = path.join(cjsDir, entry);
  const content = fs
    .readFileSync(srcPath, "utf8")
    .replace(/require\("(\.\/[^"]+)\.js"\)/g, 'require("$1.cjs")');
  const dstPath = path.join(cjsDir, entry.replace(/\.js$/, ".cjs"));
  fs.writeFileSync(dstPath, content, "utf8");
  fs.unlinkSync(srcPath);
}
