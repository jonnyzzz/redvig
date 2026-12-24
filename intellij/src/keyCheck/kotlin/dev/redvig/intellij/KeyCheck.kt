package dev.redvig.intellij

import java.io.BufferedInputStream
import java.net.StandardProtocolFamily
import java.net.UnixDomainSocketAddress
import java.nio.channels.Channels
import java.nio.channels.ServerSocketChannel
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.TimeUnit
import java.util.zip.ZipFile
import java.util.zip.ZipInputStream
import kotlin.concurrent.thread
import kotlin.system.exitProcess

/**
 * Checks that a redvig binary and the IDE module of the same release fit together, without an IDE:
 * the binary sends a request, and the keys in the module's plugin must accept it.
 *
 * Usage: key_check REDVIG MODULE_ZIP [release]     `release`: the plugin must trust the four release keys only
 */
fun main(args: Array<String>) {
    val redvig = Path.of(args[0]).toAbsolutePath()
    val work = Files.createTempDirectory(Path.of("/tmp"), "redvig-key-")
    val failure = try {
        check(redvig, Path.of(args[1]), work, "release" in args.drop(2))
    } finally {
        work.toFile().deleteRecursively()
    }
    if (failure != null) {
        System.err.println("FAIL: $failure")
        exitProcess(1)
    }
    println("OK: the plugin accepts what this redvig signs")
}

private fun check(redvig: Path, module: Path, work: Path, release: Boolean): String? {
    ZipFile(module.toFile()).use { zip ->
        for (entry in zip.entries().asSequence().filter { !it.isDirectory }) {
            val file = work.resolve("module").resolve(entry.name)
            Files.createDirectories(file.parent)
            zip.getInputStream(entry).use { Files.copy(it, file) }
        }
    }
    val plugin = work.resolve("module/redvig/lib/redvig.jar")
    val keys = RequestReader.parseKeys(keysOf(plugin))
    if (release && keys.toSet().size != 4) return "a release plugin trusts ${keys.toSet().size} keys, not 4"

    val pid = ProcessHandle.current().pid()
    val ide = privateDirectory(work.resolve(".redvig/ide"))
    val socket = ide.resolve("s")
    var answer: String? = "redvig did not connect"
    ServerSocketChannel.open(StandardProtocolFamily.UNIX).bind(UnixDomainSocketAddress.of(socket)).use { server ->
        thread(isDaemon = true) {
            server.accept().use { client ->
                val input = BufferedInputStream(Channels.newInputStream(client))
                answer = try {
                    RequestReader(keys, pid).read(input).readJars(input, work)
                    null
                } catch (e: Exception) {
                    e.message ?: e.toString()
                }
                val type = if (answer == null) "done" else "rejected"
                val line = toJson(mapOf("type" to type, "text" to answer.orEmpty())) + "\n"
                Channels.newOutputStream(client).write(line.toByteArray())
            }
        }
        Files.writeString(
            ide.resolve("$pid.json"),
            toJson(mapOf("schema" to 1, "pid" to pid, "socket" to socket.toString(), "ide" to mapOf("name" to "KeyCheck"))),
        )
        val process = ProcessBuilder(redvig.toString(), "ide").redirectErrorStream(true).apply {
            environment()["HOME"] = work.toString()
            environment()["REDVIG_MODULE_INTELLIJ"] = plugin.toString()
        }.start()
        val output = process.inputStream.bufferedReader().readText()
        if (!process.waitFor(60, TimeUnit.SECONDS) || process.exitValue() != 0) return "redvig ide failed: $output"
        if (answer == null && "KeyCheck" !in output) return "redvig ide does not list the IDE: $output"
    }
    return answer
}

private fun keysOf(jar: Path): String = ZipInputStream(Files.newInputStream(jar)).use { zip ->
    generateSequence(zip::getNextEntry).first { it.name == "redvig/keys" }
    zip.readAllBytes().decodeToString()
}
