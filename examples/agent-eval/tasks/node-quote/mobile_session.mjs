// What happened yesterday: web and app clients asked for quotes while the server ran.
import { request } from "node:http";
import { server } from "./server.mjs";
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
// The clients are other machines; node:http's client stands in for them.
const send = (body, ua) => new Promise((resolve) => {
  const data = JSON.stringify(body);
  const r = request({ host: "127.0.0.1", port, path: "/api/quotes", method: "POST", headers: { "content-type": "application/json", "content-length": Buffer.byteLength(data), "user-agent": ua } }, (res) => { res.resume(); res.on("end", () => resolve(res.statusCode)); });
  r.end(data);
});
const WEB = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) Safari/605.1.15";
console.log(await send({ items: [{ sku: "CUP-10", qty: 2 }], promo: { kind: "percent", percent: 10 } }, WEB));
console.log(await send({ items: [{ sku: "POT-03", qty: 1 }, { sku: "TEA-02", qty: 2 }] }, WEB));
console.log(await send({ items: [{ sku: "TEA-01", qty: 3 }, { sku: "CUP-10", qty: 1 }], promo: { kind: "bundle", sku: "TEA-01", buy: 3, pay: 2 }, country: "GB" }, "TeaShop-iOS/4.2 (iPhone; iOS 19.1)"));
console.log(await send({ items: [{ sku: "GFT-20", qty: 1 }], promo: { kind: "amount", amount: 500 } }, WEB));
server.close();
