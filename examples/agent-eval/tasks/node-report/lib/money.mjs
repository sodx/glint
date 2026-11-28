// Money is kept in integer cents everywhere inside the report.

/** "12.50", "1,234.56" or 12.5 (major units) -> 1250 cents. */
export function toCents(amount) {
  const n = typeof amount === "string" ? Number(amount.replace(/,/g, "")) : amount;
  return Math.round(n * 100);
}

/** Cents -> "1,234.56". */
export function fromCents(cents) {
  return (cents / 100).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

/** Converts cents between currencies with the month's fixed rates. */
export function convert(cents, from, to, rates) {
  if (from === to) return cents;
  return Math.round((cents * rates[to]) / rates[from]);
}
