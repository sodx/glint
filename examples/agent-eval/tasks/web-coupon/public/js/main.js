import { loadCart, loadCoupon } from "./api.js";
import { renderCart, renderTotal, say } from "./view.js";
import { applyCoupon } from "./coupons.js";

const cart = await loadCart();
let applied = null;
renderCart(document, cart);
renderTotal(document, cart, applied);

document.querySelector("#coupon-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const code = document.querySelector("#coupon").value;
  const coupon = await loadCoupon(code);
  if (!coupon) return say(document, "That coupon is not valid.");
  const result = applyCoupon(cart, coupon);
  if (!result.ok) return say(document, result.reason);
  applied = result;
  say(document, `Coupon ${coupon.code} applied.`);
  renderTotal(document, cart, applied);
});
