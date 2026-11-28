const symbols = { EUR: "€", USD: "$", GBP: "£" };

// Whole cents to "€12.34" with string arithmetic, so no float rounding creeps in.
export function formatMoney(cents, currency) {
  const digits = cents.toString().padStart(3, "0");
  return `${symbols[currency] ?? currency + " "}${digits.slice(0, -2)}.${digits.slice(-2)}`;
}

export function formatQty(qty) {
  return qty === 1 ? "" : `× ${qty}`;
}
