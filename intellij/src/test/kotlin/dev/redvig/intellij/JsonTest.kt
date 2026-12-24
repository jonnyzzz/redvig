package dev.redvig.intellij

import org.junit.Assert.assertEquals
import org.junit.Test

class JsonTest {
    @Test
    fun `writes values`() {
        assertEquals(
            """{"s":"x","n":1,"l":2,"b":true,"z":null,"a":[1,"y"],"m":{}}""",
            toJson(mapOf("s" to "x", "n" to 1, "l" to 2L, "b" to true, "z" to null, "a" to listOf(1, "y"), "m" to emptyMap<String, Any>())),
        )
    }

    @Test
    fun `escapes strings`() {
        // A plain string: in a raw string Kotlin would turn the expected   into the character itself.
        assertEquals("\"a\\\"b\\\\c\\nd\\te\\u0001f\\u2028\"", toJson("a\"b\\c\nd\te\u0001f "))
    }
}
