// Dev server for the cart page: static files from public/ and a small JSON API.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, basename } from "node:path";
import { cart, coupon } from "./api/shop.mjs";

const root = new URL("./public/", import.meta.url).pathname;
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css" };
// In development the page loads the team's debug snippet (Glint), from GLINT_URL when set.
const glint = process.env.GLINT_URL || "http://127.0.0.1:23600";
const project = basename(process.cwd());

const json = (res, status, body) => {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
};

createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  try {
    if (url.pathname === "/api/cart") return json(res, 200, await cart());
    if (url.pathname.startsWith("/api/coupons/")) {
      const c = await coupon(decodeURIComponent(url.pathname.split("/")[3]));
      return c ? json(res, 200, c) : json(res, 404, { error: "unknown coupon" });
    }
    const file = join(root, url.pathname === "/" ? "index.html" : url.pathname);
    let body = await readFile(file);
    if (file.endsWith(".html")) body = String(body).replace("%DEV_SNIPPET%", `<script src="${glint}/v1/browser.js" data-project="${project}"></script>`);
    res.writeHead(200, { "content-type": types[extname(file)] || "application/octet-stream" });
    res.end(body);
  } catch {
    res.writeHead(404).end("not found");
  }
}).listen(Number(process.env.PORT || 8080), "127.0.0.1");
