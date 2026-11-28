import { fetchCart } from "./api-client.js";
import { priceLines } from "./pricing.js";
import { renderCart } from "./cart-view.js";

const user = new URLSearchParams(location.search).get("user") || "u7";
const cart = await fetchCart(user);
renderCart(document, priceLines(cart));
