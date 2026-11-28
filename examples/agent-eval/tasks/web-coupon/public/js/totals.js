export function subtotalCents(cart) {
  return cart.lines.reduce((s, l) => s + l.cents * l.qty, 0);
}
