import { load } from "../lib/db.mjs";

export const cartOf = (userId) => load("carts")[userId] || [];
