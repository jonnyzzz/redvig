/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's OutputFormattersTest.kt (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import java.nio.file.Path
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class OutputTest {
    private data class Problem(val path: Path, val line: Int, val fix: String?)
    private class Plain(val name: String) {
        val length by lazy { name.length }
    }

    private val refs = listOf(mapOf("path" to "/Foo.kt", "line" to 10), mapOf("path" to "/Bar.kt", "line" to 20))

    @Test
    fun `json of maps, lists, and scalars`() {
        val value = linkedMapOf(
            "text" to "a \"b\"\\\n\t\u0001é", "list" to listOf(1, 2.5, true, null), "empty" to emptyList<Any>(), 1 to emptyMap<String, Any>(),
            "array" to intArrayOf(3), "sequence" to sequenceOf('c'), "nan" to Double.NaN,
        )
        assertEquals(
            """
            {
              "text": "a \"b\"\\\n\t\u0001é",
              "list": [
                1,
                2.5,
                true,
                null
              ],
              "empty": [],
              "1": {},
              "array": [
                3
              ],
              "sequence": [
                "c"
              ],
              "nan": null
            }
            """.trimIndent(),
            formatJson(value),
        )
    }

    @Test
    fun `json of objects`() {
        assertEquals("{\n  \"path\": \"/a.kt\",\n  \"line\": 1,\n  \"fix\": null\n}", formatJson(Problem(Path.of("/a.kt"), 1, null)))
        assertEquals("{\n  \"name\": \"x\"\n}", formatJson(Plain("x")))
        assertEquals("{\n  \"first\": 1,\n  \"second\": \"SECONDS\"\n}", formatJson(1 to java.util.concurrent.TimeUnit.SECONDS))
        // Anything else says what it is itself, and is not taken apart.
        assertEquals("\"PT1S\"", formatJson(java.time.Duration.ofSeconds(1)))
    }

    @Test
    fun `a value in itself is an error, not an endless loop`() {
        val list = ArrayList<Any>().also { it.add(it) }
        assertThrows(IllegalArgumentException::class.java) { formatJson(list) }
    }

    @Test
    fun `csv quotes what needs it`() {
        assertEquals("k,\"a,b\"\n1,\n\"say \"\"hi\"\"\",\"x\ny\"", formatCsv(listOf("k", "a,b"), listOf(listOf(1, null), listOf("say \"hi\"", "x\ny"))))
        assertEquals("a", formatCsv(listOf("a"), emptyList()))
    }

    @Test
    fun `csv with a dictionary`() {
        val rows = listOf(listOf(1, "/Foo.java"), listOf(2, "/Bar.java"), listOf(3, "/Foo.java"), listOf(4, null))
        assertEquals("@path:\n  p1=/Foo.java\n  p2=/Bar.java\nidx,path\n1,p1\n2,p2\n3,p1\n4,", formatCsv(listOf("idx", "path"), rows, setOf("path", "no such column")))
    }

    @Test
    fun `csv rejects rows that do not fit`() {
        assertThrows(IllegalArgumentException::class.java) { formatCsv(emptyList(), emptyList()) }
        val e = assertThrows(IllegalArgumentException::class.java) { formatCsv(listOf("a", "b"), listOf(listOf(1, 2), listOf(1))) }
        assertEquals("printCsv: row[1] has 1 cells, but there are 2 headers", e.message)
    }

    @Test
    fun `toon scalars`() {
        val expected = mapOf(
            null to "null", 42 to "42", 3.10 to "3.1", 1e10 to "10000000000", true to "true", "hello world" to "hello world",
            "null" to "\"null\"", "42" to "\"42\"", "" to "\"\"", " x" to "\" x\"", "a,b" to "\"a,b\"", "a\nb" to "\"a\\nb\"", "-x" to "\"-x\"",
        )
        for ((value, toon) in expected) assertEquals(toon, formatToon(value))
    }

    @Test
    fun `toon lists`() {
        assertEquals("[0]:", formatToon(emptyList<Any>()))
        assertEquals("[3]: 1,a,null", formatToon(arrayOf<Any?>(1, "a", null)))
        assertEquals("[2]{path,line}:\n  /Foo.kt,10\n  /Bar.kt,20", formatToon(refs))
        assertEquals("[2]{path,line,fix}:\n  /a.kt,1,null\n  /b.kt,2,cast", formatToon(listOf(Problem(Path.of("/a.kt"), 1, null), Problem(Path.of("/b.kt"), 2, "cast"))))
    }

    @Test
    fun `toon records with different keys`() {
        assertEquals(
            """
            [4]:
              - path: /a.kt
                line: 1
              - refs[2]{path,line}:
                  /Foo.kt,10
                  /Bar.kt,20
                more:
                  "a b": 1
              - [2]: 1,2
              - x
            """.trimIndent(),
            formatToon(listOf(mapOf("path" to "/a.kt", "line" to 1), mapOf("refs" to refs, "more" to mapOf("a b" to 1)), listOf(1, 2), "x")),
        )
    }

    @Test
    fun `toon maps`() {
        assertEquals(
            "symbol: process\nrefs[2]{path,line}:\n  /Foo.kt,10\n  /Bar.kt,20\nowner:\n  id: 1\nnone[0]:",
            formatToon(linkedMapOf("symbol" to "process", "refs" to refs, "owner" to mapOf("id" to 1), "none" to emptyList<Any>())),
        )
    }
}
