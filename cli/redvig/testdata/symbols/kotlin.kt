// A sample.
@file:Suppress("unused")
package shop.till

import shop.model.Item
import shop.model.Price as Cost
import shop.store.*
import java.util.UUID.randomUUID

const val LIMIT = 10
private val names = listOf("a", "b")
val Item.total: Int get() = price * LIMIT
var count: Int = 0
    set(value) { field = value + 1 }

typealias Handler = (event: Item, Int) -> Unit

annotation class Fast(val level: Int)

interface Closeable { val open: Boolean; fun close() { } }

@Fast(level = 1)
open class Shop<T : Item>(private val items: List<T>, size: Int = LIMIT) : Base(size), Closeable, Named by items {
    override var open: Boolean = size > 0
    private lateinit var till: Till
    init { val first = items[0]; count += first.price }

    constructor(item: T) : this(listOf(item)) { till = Till() }

    @Synchronized
    fun <R> sell(item: T, block: (T) -> R): R? {
        val (price, tax) = item.cost()
        for (i in 0 until count) println("$i of ${item.name} $price")
        try { till.ring(price + tax) } catch (e: IllegalStateException) { log(e) }
        val add = { extra: Int -> price + extra }
        when (val state = till.state) { is Open -> state.go(); else -> return null }
        items.map { it.price }.filter(::isGood).forEach { p -> add(p) }
        return block(item)
    }

    override fun close() = till.close()

    companion object {
        const val SIZE = 3
        fun create(): Shop<Item> = Shop(emptyList())
    }

    inner class Drawer { fun pull() = this@Shop.close() }
    object Empty : Drawer()
}

data class Point(val x: Int, var y: Int)
sealed interface State
enum class Color(val rgb: Int) {
    RED(1),
    GREEN(2) {
        override fun mix() = RED
    };

    val dark = rgb < 3
    open fun mix(): Color = this
}

fun Item.show(prefix: String = names.first()): String = prefix + this.name
fun main() {
    val local = object : Closeable { override fun close() { } }
    fun inner(x: Int) = x to local
    inner(1)
    Shop.create().sell(Item(), block = Shop.Companion::create)
}

context(till: Till, _: Session)
fun `ring it`(state: State) = when (state) {
    is Open if state.good -> till.`when`($$"""$${LIMIT} ${not}""")
    else -> `ring it`(Shop::till)
}
private inline fun <reified T : Item> T.check(vararg all: T, run: context(Till) () -> Unit = {}) where T : Closeable { run() }

fun broken( {
}

fun last(p: Point) = p.x
