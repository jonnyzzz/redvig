package dev.redvig.intellij

/**
 * Writes JSON for the API. The plugin only ever writes JSON (requests carry query parameters and a
 * JAR), so a small encoder avoids bundling a JSON library into the IDE.
 *
 * Supports maps with string keys, lists, strings, numbers, booleans, and null.
 */
internal fun toJson(value: Any?): String = StringBuilder().also { it.appendJson(value) }.toString()

private fun StringBuilder.appendJson(value: Any?) {
    when (value) {
        null -> append("null")
        is String -> appendJsonString(value)
        is Boolean, is Int, is Long -> append(value.toString())
        is Map<*, *> -> {
            append('{')
            value.entries.forEachIndexed { i, (k, v) ->
                if (i > 0) append(',')
                appendJsonString(k as String)
                append(':')
                appendJson(v)
            }
            append('}')
        }
        is Iterable<*> -> {
            append('[')
            value.forEachIndexed { i, v ->
                if (i > 0) append(',')
                appendJson(v)
            }
            append(']')
        }
        else -> error("Cannot write ${value::class.java.name} as JSON")
    }
}

private fun StringBuilder.appendJsonString(s: String) {
    append('"')
    for (c in s) {
        when (c) {
            '"' -> append("\\\"")
            '\\' -> append("\\\\")
            '\n' -> append("\\n")
            '\r' -> append("\\r")
            '\t' -> append("\\t")
            else -> if (c < ' ' || c == ' ' || c == ' ') {
                append("\\u").append(c.code.toString(16).padStart(4, '0'))
            } else {
                append(c)
            }
        }
    }
    append('"')
}
