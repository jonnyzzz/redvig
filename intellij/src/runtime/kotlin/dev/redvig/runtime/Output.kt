/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's OutputFormatters.kt (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import java.lang.reflect.Modifier
import java.math.BigDecimal
import java.nio.file.Path

// The runtime JAR carries no libraries, so these are small writers instead of Jackson.

/** The value as nothing but maps with string keys, lists, strings, numbers, booleans, and null. */
private fun plain(value: Any?, depth: Int = 0): Any? {
    require(depth < 100) { "The value is nested 100 levels deep: does it contain itself?" }
    fun list(items: Iterable<Any?>) = items.map { plain(it, depth + 1) }
    return when (value) {
        null, is String, is Boolean -> value
        is Double -> value.takeIf { it.isFinite() }
        is Float -> value.takeIf { it.isFinite() }
        is Number -> value
        is Map<*, *> -> value.entries.associate { (k, v) -> k.toString() to plain(v, depth + 1) }
        is Path -> value.toString() // It is an Iterable of its names.
        is Iterable<*> -> list(value)
        is Sequence<*> -> list(value.asIterable())
        else -> when {
            value.javaClass.isArray -> list(List(java.lang.reflect.Array.getLength(value)) { java.lang.reflect.Array.get(value, it) })
            else -> properties(value)?.mapValues { (_, v) -> plain(v, depth + 1) } ?: value.toString()
        }
    }
}

/** The properties of a record, a data class, or an object of the script's own classes; null for anything else. */
private fun properties(value: Any): Map<String, Any?>? {
    val type = value.javaClass
    if (value is Enum<*>) return null
    type.recordComponents?.let { components ->
        return components.associate { it.name to it.accessor.apply { isAccessible = true }.invoke(value) }
    }
    val ours = type.classLoader != null && type.classLoader === ScriptContext::class.java.classLoader
    if (!ours && type.methods.none { it.name == "component1" }) return null
    return type.declaredFields
        .filter { !Modifier.isStatic(it.modifiers) && '$' !in it.name }
        .associate { it.name to it.apply { isAccessible = true }.get(value) }
}

internal fun formatJson(value: Any?): String = StringBuilder().also { it.json(plain(value), "\n") }.toString()

private fun StringBuilder.json(value: Any?, indent: String) {
    fun <T> block(open: Char, close: Char, items: Collection<T>, item: (T) -> Unit) {
        append(open)
        items.forEachIndexed { i, it ->
            append(if (i > 0) "," else "").append(indent).append("  ")
            item(it)
        }
        append(if (items.isEmpty()) "" else indent).append(close)
    }
    when (value) {
        is Map<*, *> -> block('{', '}', value.entries) { (k, v) ->
            append(quoted(k as String)).append(": ")
            json(v, "$indent  ")
        }
        is List<*> -> block('[', ']', value) { json(it, "$indent  ") }
        is String -> append(quoted(value))
        else -> append(value)
    }
}

private fun quoted(s: String) = buildString {
    append('"')
    for (c in s) {
        when {
            c == '"' || c == '\\' -> append('\\').append(c)
            c == '\n' -> append("\\n")
            c == '\r' -> append("\\r")
            c == '\t' -> append("\\t")
            c < ' ' -> append("\\u").append(c.code.toString(16).padStart(4, '0'))
            else -> append(c)
        }
    }
    append('"')
}

/** RFC 4180, but with `\n` line ends. An id is the first letter of the column and a number. */
internal fun formatCsv(headers: List<String>, rows: Iterable<List<Any?>>, dictColumns: Set<String> = emptySet()): String {
    require(headers.isNotEmpty()) { "printCsv: headers must not be empty" }
    val ids = headers.map { if (it in dictColumns) LinkedHashMap<String, String>() else null }
    val lines = rows.mapIndexed { i, row ->
        require(row.size == headers.size) { "printCsv: row[$i] has ${row.size} cells, but there are ${headers.size} headers" }
        row.mapIndexed { column, cell ->
            val text = cell?.toString().orEmpty()
            val known = ids[column]
            if (known == null || cell == null) {
                csvCell(text)
            } else {
                known.getOrPut(text) { "${headers[column].firstOrNull(Char::isLetterOrDigit)?.lowercase() ?: "d"}${known.size + 1}" }
            }
        }.joinToString(",")
    }
    val dictionaries = headers.zip(ids).filter { !it.second.isNullOrEmpty() }
        .flatMap { (name, known) -> listOf("@$name:") + known!!.map { (text, id) -> "  $id=$text" } }
    return (dictionaries + headers.joinToString(",", transform = ::csvCell) + lines).joinToString("\n")
}

private fun csvCell(text: String) =
    if (text.any { it in ",\"\n\r" }) "\"${text.replace("\"", "\"\"")}\"" else text

/** Token-Oriented Object Notation, https://github.com/toon-format/spec. */
internal fun formatToon(value: Any?): String {
    val lines = ArrayList<String>()
    when (val plain = plain(value)) {
        is Map<*, *> -> plain.forEach { (k, v) -> lines.toonField(toonKey(k), v, 0) }
        is List<*> -> lines.toonList("", plain, 0)
        else -> lines += toonScalar(plain)
    }
    return lines.joinToString("\n")
}

private fun indent(depth: Int) = "  ".repeat(depth)

/** [head] is the start of the line, up to the key. What belongs to the field is one level below [depth]. */
private fun MutableList<String>.toonField(head: String, value: Any?, depth: Int) {
    when (value) {
        is Map<*, *> -> {
            add("$head:")
            value.forEach { (k, v) -> toonField(indent(depth + 1) + toonKey(k), v, depth + 1) }
        }
        is List<*> -> toonList(head, value, depth)
        else -> add("$head: ${toonScalar(value)}")
    }
}

private fun MutableList<String>.toonList(head: String, list: List<*>, depth: Int) {
    val inside = indent(depth + 1)
    fun scalar(value: Any?) = value !is Map<*, *> && value !is List<*>
    val keys = (list.firstOrNull() as? Map<*, *>)?.keys.orEmpty()
    when {
        list.isEmpty() -> add("$head[0]:")
        list.all(::scalar) -> add("$head[${list.size}]: ${list.joinToString(",", transform = ::toonScalar)}")
        keys.isNotEmpty() && list.all { it is Map<*, *> && it.keys == keys && it.values.all(::scalar) } -> {
            add("$head[${list.size}]{${keys.joinToString(",", transform = ::toonKey)}}:")
            list.forEach { row -> add(inside + keys.joinToString(",") { toonScalar((row as Map<*, *>)[it]) }) }
        }
        else -> {
            add("$head[${list.size}]:")
            for (item in list) {
                when (item) {
                    is Map<*, *> -> {
                        if (item.isEmpty()) add("$inside-")
                        item.entries.forEachIndexed { i, (k, v) ->
                            toonField(inside + (if (i == 0) "- " else "  ") + toonKey(k), v, depth + 2)
                        }
                    }
                    is List<*> -> toonList("$inside- ", item, depth + 1)
                    else -> add("$inside- ${toonScalar(item)}")
                }
            }
        }
    }
}

private val TOON_KEY = Regex("[A-Za-z_][A-Za-z0-9_.]*")
private val NUMBER = Regex("-?\\d+(\\.\\d+)?([eE][+-]?\\d+)?")

private fun toonKey(key: Any?) = key.toString().let { if (TOON_KEY.matches(it)) it else quoted(it) }

private fun toonScalar(value: Any?): String = when (value) {
    is Double, is Float -> BigDecimal(value.toString()).stripTrailingZeros().toPlainString()
    is String -> {
        val ambiguous = value.isEmpty() || value != value.trim() || value.startsWith("-") ||
            value == "null" || value == "true" || value == "false" || NUMBER.matches(value)
        if (ambiguous || value.any { it in ",:\"\\[]{}" || it < ' ' }) quoted(value) else value
    }
    else -> value.toString()
}
