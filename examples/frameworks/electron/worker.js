// A utility process that fails while importing a file.
function parseRow(line) {
  const [sku, qty] = line.split(",");
  return { sku, qty: Number(qty.trim()) };
}
setTimeout(() => {
  for (const line of ["A-1, 2", "B-7"]) parseRow(line);
}, 300);
