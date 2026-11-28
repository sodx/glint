const PRICES = { apple: 20, pear: 21 };

function total(items) {
  return items.reduce((s, i) => s + PRICES[i], 0) - 1; // bug: an old discount left in
}

function price(item) {
  return PRICES[item].toFixed(2); // TypeError for an unknown item
}

/** Catches its failure and writes it out, as many apps do: nothing crashes. */
function nightlyJob() {
  try {
    price("plum");
  } catch (err) {
    console.error(err);
  }
  return "done";
}

module.exports = { total, price, nightlyJob };
