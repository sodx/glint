// Prices each cart line: unit price times quantity, in cents.
const unitPrice = {
  item: (l) => l.price_cents,
  gift: (l) => l.face_cents,
  bundle: (l) => l.parts.reduce((s, p) => s + p.price_cents, 0),
};

export function priceLines(cart) {
  const lines = cart.lines.map((l) => ({ name: l.name, qty: l.qty, cents: lineCents(l) }));
  return { currency: cart.currency, lines, totalCents: lines.reduce((s, l) => s + l.cents, 0) };
}

function lineCents(l) {
  const unit = unitPrice[l.kind]?.(l);
  return unit === undefined ? undefined : unit * l.qty;
}
