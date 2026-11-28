export async function fetchCart(user) {
  const r = await fetch(`/api/cart/${encodeURIComponent(user)}`);
  if (!r.ok) throw new Error(`cart: HTTP ${r.status}`);
  return r.json();
}
