// Prisma and better-sqlite3 for Glint's framework check. Nothing in it mentions Glint: the global
// shim (NODE_OPTIONS=--import=.../global.mjs) hooks in.
//
//   DATABASE_URL=file:/path/to/app.db node app.mjs
import Database from "better-sqlite3";
import { PrismaClient } from "@prisma/client";

const db = new Database(":memory:");
db.exec("create table orders (id integer primary key, customer text unique, total real)");
const insert = db.prepare("insert into orders (customer, total) values (?, ?)");
insert.run("ada", 42.5);
try {
  insert.run("ada", 1);
} catch (err) {
  console.log("sqlite:", err.code);
}
console.log("sqlite rows:", db.prepare("select id, total from orders where customer = ?").all("ada").length);

const prisma = new PrismaClient();
await prisma.user.deleteMany();
await prisma.user.create({ data: { email: "ada@example.com", name: "Ada" } });
try {
  await prisma.user.create({ data: { email: "ada@example.com", name: "Again" } });
} catch (err) {
  console.log("prisma:", err.code);
}
const found = await prisma.user.findMany({ where: { email: "ada@example.com" } });
console.log("prisma rows:", found.length);
await prisma.$transaction(async (tx) => {
  await tx.user.updateMany({ where: { name: "Ada" }, data: { name: "Ada L" } });
});
await prisma.$disconnect();
