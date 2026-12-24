package dev.redvig.intellij.testScripts

import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigScript
import kotlinx.coroutines.delay

class Hello : RedvigScript {
    override suspend fun run(context: RedvigContext) {
        context.println("hello")
        delay(10)
        context.println("project=${context.project}")
    }
}

class Fails : RedvigScript {
    override suspend fun run(context: RedvigContext) {
        context.println("before")
        error("boom")
    }
}

/** Runs longer than the test's heartbeat interval. */
class Sleeps : RedvigScript {
    override suspend fun run(context: RedvigContext) {
        delay(500)
    }
}

/** Waits until cancelled, then says so in a system property: the test loads it from a separate JAR. */
class Hangs : RedvigScript {
    override suspend fun run(context: RedvigContext) {
        try {
            context.println("waiting")
            delay(Long.MAX_VALUE)
        } finally {
            System.setProperty("redvig.test.hangs.cancelled", "true")
        }
    }
}

class NotAScript
