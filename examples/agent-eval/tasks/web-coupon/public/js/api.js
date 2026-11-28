export async function loadCart() {
  return (await fetch("/api/cart")).json();
}

export async function loadCoupon(code) {
  const r = await fetch(`/api/coupons/${encodeURIComponent(code)}`);
  return r.ok ? r.json() : null;
}
