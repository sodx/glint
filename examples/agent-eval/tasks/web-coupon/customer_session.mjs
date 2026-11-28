// This morning: a customer tried their coupon on the cart page, twice.
import { withCart } from "./cdp.mjs";
await withCart(async (page) => { await page.apply("spring15"); await page.apply("SPRING15"); });
