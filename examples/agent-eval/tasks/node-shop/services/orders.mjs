import { load } from "../lib/db.mjs";

export const order = (id) => load("orders").find((o) => o.id === id);
