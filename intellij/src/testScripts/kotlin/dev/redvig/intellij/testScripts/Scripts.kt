package dev.redvig.intellij.testScripts

import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigEntry
import kotlinx.coroutines.delay

class Hello : RedvigEntry {
    override suspend fun run(context: RedvigContext) {
        context.send("output", "hello")
        delay(10)
        context.send("output", "name=${context.arguments["name"]}")
    }
}

class Fails : RedvigEntry {
    override suspend fun run(context: RedvigContext) {
        context.send("output", "before")
        error("boom")
    }
}

/** Runs longer than the test's heartbeat interval. */
class Sleeps : RedvigEntry {
    override suspend fun run(context: RedvigContext) {
        delay(500)
    }
}

/** Waits until cancelled, then says so in a system property: the test loads it from a separate JAR. */
class Hangs : RedvigEntry {
    override suspend fun run(context: RedvigContext) {
        try {
            context.send("output", "waiting")
            delay(Long.MAX_VALUE)
        } finally {
            System.setProperty("redvig.test.hangs.cancelled", "true")
        }
    }
}

class NotAnEntry
