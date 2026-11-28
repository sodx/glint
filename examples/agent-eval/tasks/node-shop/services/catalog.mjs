import { load } from "../lib/db.mjs";

export const catalog = () => load("products");
export const product = (sku) => catalog().find((p) => p.sku === sku);
