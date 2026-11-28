import { formatMoney, formatQty } from "./money.js";
import { lineLabel } from "./labels.js";

export function renderCart(doc, priced) {
  const body = doc.querySelector("#lines tbody");
  for (const line of priced.lines) {
    const tr = doc.createElement("tr");
    tr.innerHTML = `<td>${lineLabel(line)}</td><td>${formatQty(line.qty)}</td><td class="amount">${formatMoney(line.cents, priced.currency)}</td>`;
    body.append(tr);
  }
  doc.querySelector("#total").textContent = `Total ${formatMoney(priced.totalCents, priced.currency)}`;
  doc.querySelector("#lines").hidden = false;
  doc.querySelector("#total").hidden = false;
  doc.querySelector("#status").remove();
}
