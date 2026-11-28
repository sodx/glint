// Shop API. Routes live in routes/, business rules in services/. Errors are logged to stderr
// (the process manager keeps that log) and answered with a generic 500.
import http from "node:http";
import { route } from "./routes/index.mjs";

export function createServer() {
  return http.createServer(async (req, res) => {
    const url = new URL(req.url, "http://localhost");
    try {
      const { status = 200, body } = await route(req.method, url.pathname, url.searchParams);
      res.writeHead(status, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    } catch (err) {
      console.error(err);
      res.writeHead(500, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: "internal" }));
    }
  });
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const port = Number(process.env.PORT || 8700);
  createServer().listen(port, "127.0.0.1", () => console.log(`shop on :${port}`));
}
