// Prices include VAT; the quote shows the VAT part per rate.
const RATES = { standard: 20, reduced: 5 };

export function vatOf(lines) {
  const out = {};
  for (const l of lines) {
    const net = l.total - l.discount;
    const rate = RATES[l.vat];
    out[l.vat] = (out[l.vat] || 0) + Math.round((net * rate) / (100 + rate));
  }
  return out;
}
