export function shippingFor(subtotal, country) {
  if (country !== "GB") return subtotal >= 8000 ? 900 : 1900;
  return subtotal >= 4000 ? 0 : 495;
}
