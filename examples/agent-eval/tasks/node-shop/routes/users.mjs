import { user, regionOf } from "../services/users.mjs";

export function one(id) {
  const u = user(id);
  return u ? { body: { id: u.id, name: u.name, region: regionOf(u) } } : { status: 404, body: { error: "no such user" } };
}
