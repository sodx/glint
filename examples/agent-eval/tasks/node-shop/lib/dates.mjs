/** date + n business days (Monday to Friday). */
export function addBusinessDays(date, n) {
  if (!Number.isInteger(n) || n < 0) throw new RangeError(`business days must be a whole number >= 0, got ${n}`);
  const d = new Date(date);
  let left = n;
  while (left > 0) {
    d.setUTCDate(d.getUTCDate() + 1);
    const day = d.getUTCDay();
    if (day !== 0 && day !== 6) left--;
  }
  return d;
}

export const isoDate = (d) => d.toISOString().slice(0, 10);
