// Quote API for the web shop and the mobile apps: `node server.mjs` serves POST /api/quotes on :8091.
import { createServer } from "node:http";
import { quote } from "./src/quote.mjs";
import { access } from "./src/log.mjs";

function readJson(req) {
  return new Promise((resolve, reject) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      try {
        resolve(JSON.parse(body || "{}"));
      } catch (e) {
        e.status = 400;
        reject(e);
      }
    });
  });
}

export const server = createServer(async (req, res) => {
  const t0 = Date.now();
  let status = 200;
  let out;
  try {
    if (req.method !== "POST" || req.url !== "/api/quotes") {
      status = 404;
      out = { error: "not found" };
    } else {
      out = quote(await readJson(req));
    }
  } catch (e) {
    status = e.status || 500;
    out = { error: status === 500 ? "internal error" : e.message };
    if (status === 500) console.error(e);
  }
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(out));
  access(`${req.method} ${req.url} ${status} ${Date.now() - t0}ms ua="${req.headers["user-agent"] || ""}"`);
});

if (import.meta.url === `file://${process.argv[1]}`) {
  const port = Number(process.env.PORT || 8091);
  server.listen(port, "127.0.0.1", () => console.log(`quotes on :${port}`));
}
