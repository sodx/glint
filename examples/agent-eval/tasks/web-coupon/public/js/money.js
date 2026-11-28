export function formatMoney(cents) {
  const s = String(cents).padStart(3, "0");
  return `€${s.slice(0, -2)}.${s.slice(-2)}`;
}
