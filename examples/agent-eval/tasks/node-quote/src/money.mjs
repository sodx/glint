// Amounts are integer cents everywhere; anything else is a bug upstream.
export function cents(amount) {
  if (!Number.isInteger(amount)) throw new TypeError(`amount must be integer cents, got ${amount}`);
  return amount;
}

export const sum = (xs) => xs.reduce((a, b) => a + b, 0);
export const pct = (amount, percent) => Math.round((amount * percent) / 100);
