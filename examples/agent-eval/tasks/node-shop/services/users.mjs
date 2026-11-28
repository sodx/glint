import { load } from "../lib/db.mjs";

export const user = (id) => load("users").find((u) => u.id === id);

/** Shipping and tax region of a user: the address country, upper case (accounts made before 2025 stored it lower case). */
export function regionOf(u) {
  return String(u.address?.country || u.region || "US").toUpperCase();
}
