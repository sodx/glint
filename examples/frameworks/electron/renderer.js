// The page: a failed request, a logged error and an uncaught TypeError.
console.error("could not restore the draft order", { id: 42 });

fetch("http://127.0.0.1:9/api/orders").catch(() => {});

function total(order) {
  return order.lines.reduce((sum, l) => sum + l.price * l.qty, 0);
}

setTimeout(() => {
  document.getElementById("orders").textContent = `Total: ${total({ id: 7 })}`;
}, 200);
