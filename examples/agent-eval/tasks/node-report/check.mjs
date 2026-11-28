// Exit 0 when the March report has the right totals for every region.
import { execFileSync } from "node:child_process";

let out = "";
try {
  out = execFileSync(process.execPath, ["report.mjs", "2026-03"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
} catch (e) {
  console.error("report failed");
  process.exit(1);
}
const want = { US: "1,245.75", UK: "76.40", EU: "153.75" };
const bad = Object.entries(want).filter(([r, v]) => !new RegExp(`^${r}\\s+\\S${v.replace(/[.,]/g, "\\$&")}$`, "m").test(out.replace(/ +(?=\S*$)/gm, "")));
if (bad.length) {
  console.error("wrong totals: " + bad.map(([r]) => r).join(", "));
  process.exit(1);
}
console.log("ok");
