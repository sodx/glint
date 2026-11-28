import { formatMoney } from "./money.js";
import { subtotalCents } from "./totals.js";

export function renderCart(doc, cart) {
  doc.querySelector("#lines").innerHTML = cart.lines.map((l) => `<li>${l.name} × ${l.qty}: ${formatMoney(l.cents * l.qty)}</li>`).join("");
}

export function renderTotal(doc, cart, applied) {
  const sub = subtotalCents(cart);
  const total = sub - (applied ? applied.offCents : 0);
  doc.querySelector("#total").textContent = `Total ${formatMoney(total)}`;
}

export function say(doc, text) {
  doc.querySelector("#msg").textContent = text;
}
