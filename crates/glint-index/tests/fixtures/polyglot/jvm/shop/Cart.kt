package shop

import shop.Rates

class Cart {
    fun total(): Int = Rates().rate() + 1
}
