// A shop screen with one button per thing Glint picks up. Nothing here imports Glint:
// metro.config.js adds it to development bundles, and glint() is a global there.
import { Button, ScrollView, StyleSheet, Text } from "react-native";

const API = "http://127.0.0.1:9/api/orders"; // nothing listens there: a failed request

function priceOf(cart) {
  return cart.items.reduce((sum, item) => sum + item.product.price * item.qty, 0);
}

export default function App() {
  const cart = { id: 7, items: [{ product: { sku: "tea", price: 4.5 }, qty: 2 }, { product: null, qty: 1 }] };
  return (
    <ScrollView contentContainerStyle={styles.page}>
      <Text style={styles.title}>Glint shop</Text>
      <Button title="glint(cart)" onPress={() => glint(cart).label("cart")} />
      <Button title="console.error" onPress={() => console.error("Checkout failed for cart %d", cart.id)} />
      <Button title="Throw in a handler" onPress={() => priceOf(cart)} />
      <Button title="Unhandled rejection" onPress={() => Promise.reject(new RangeError("quantity must be positive"))} />
      <Button title="Failed fetch" onPress={() => fetch(API).catch(() => {})} />
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  page: { padding: 32, gap: 12, paddingTop: 96 },
  title: { fontSize: 24, fontWeight: "600" },
});
