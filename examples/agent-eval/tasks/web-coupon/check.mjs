// Exit 0 when every valid coupon applies on the cart page (and invalid ones are refused).
import { withCart } from "./cdp.mjs";

const want = {
  WELCOME10: "Total €95.40",
  FIVEOFF: "Total €101.00",
  SPRING15: "Total €90.10",
};
const got = await withCart(async (page) => {
  const out = {};
  for (const code of [...Object.keys(want), "OLD20"]) {
    await page.reload();
    out[code] = await page.apply(code);
  }
  return out;
});
// Counts only: which coupon fails is for the page to tell.
const wrong = Object.entries(want).filter(([code, total]) => got[code].total !== total).length;
const refused = got.OLD20.msg === "That coupon is not valid.";
const bad = wrong + (refused ? 0 : 1);
console.log(bad ? `${wrong} of ${Object.keys(want).length} valid coupons did not apply${refused ? "" : "; an expired coupon was accepted"}` : "coupons ok");
process.exit(bad ? 1 : 0);
