package dev.redvig.intellij

import java.io.DataInputStream
import java.io.EOFException
import java.io.InputStream
import java.net.URLDecoder
import java.nio.file.Files
import java.nio.file.Path
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.PublicKey
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.util.Base64
import kotlin.math.abs

internal class Rejected(message: String) : Exception(message)

/** A request whose signature, target, time, and nonce are right. The JARs still follow in the stream. */
internal class Request(val className: String, val arguments: Map<String, String>, private val jars: List<Pair<Int, String>>) {
    /** Reads the JARs. Each must have the signed SHA-256, or nothing of the request runs. */
    fun readJars(input: InputStream, directory: Path): List<Path> = jars.map { (size, sha256) ->
        val bytes = input.readNBytes(size)
        if (bytes.size != size) throw EOFException("the request ended inside a JAR")
        val actual = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        if (actual != sha256) throw Rejected("a JAR does not match its signed hash")
        Files.createTempFile(directory, "redvig-", ".jar").also { Files.write(it, bytes) }
    }
}

/**
 * Accepts only what a trusted redvig signed for this process, just now, and once
 * (specs/intellij/plugin.md, § Request).
 */
internal class RequestReader(
    private val keys: List<PublicKey>,
    private val pid: Long,
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val seen = HashMap<String, Long>()

    fun read(input: InputStream): Request {
        val data = DataInputStream(input)
        val magic = ByteArray(MAGIC.length).also(data::readFully)
        if (!magic.contentEquals(MAGIC.toByteArray())) throw Rejected("not a redvig request")
        val signature = ByteArray(64).also(data::readFully)
        val length = data.readInt()
        if (length !in 1..MAX_HEADER) throw Rejected("a header of $length bytes")
        val header = ByteArray(length).also(data::readFully)
        // Nothing of the header is looked at before this.
        if (keys.none { verifies(it, header, signature) }) throw Rejected("the signature is not from a trusted key")
        return parse(header.decodeToString())
    }

    private fun parse(header: String): Request {
        val lines = header.lines().filter { it.isNotEmpty() }.map { it.substringBefore('=') to it.substringAfter('=') }
        fun one(name: String) = lines.singleOrNull { it.first == name }?.second ?: throw Rejected("no single $name")
        if (one("pid").toLongOrNull() != pid) throw Rejected("the request is for another process")
        val time = one("time").toLongOrNull() ?: throw Rejected("no time")
        remember(one("nonce"), time)
        val jars = lines.filter { it.first == "jar" }.map { (_, value) ->
            val size = value.substringBefore(' ').toIntOrNull()?.takeIf { it in 1..MAX_JAR } ?: throw Rejected("a bad JAR size")
            size to value.substringAfter(' ')
        }
        val arguments = lines.filter { it.first.startsWith("arg.") }
            .associate { (name, value) -> name.removePrefix("arg.") to URLDecoder.decode(value, Charsets.UTF_8) }
        return Request(one("class"), arguments, jars)
    }

    @Synchronized
    private fun remember(nonce: String, time: Long) {
        val now = now()
        if (abs(now - time) > WINDOW_MS) throw Rejected("the request is too old, or the clock changed")
        seen.values.removeIf { now - it > 2 * WINDOW_MS }
        if (seen.putIfAbsent(nonce, now) != null) throw Rejected("the request was used before")
    }

    companion object {
        const val MAGIC = "redvig-ide-1\n"
        const val WINDOW_MS = 60_000L
        private const val MAX_HEADER = 4 * 1024 * 1024
        private const val MAX_JAR = 256 * 1024 * 1024
        /** What an X.509 Ed25519 public key has before its 32 raw bytes. */
        private val X509_PREFIX = Base64.getDecoder().decode("MCowBQYDK2VwAyEA")

        /** The keys built into this plugin: one per line, base64, then a name. */
        fun builtInKeys(): List<PublicKey> {
            val text = RequestReader::class.java.getResource("/redvig/keys")!!.readText()
            return parseKeys(text)
        }

        fun parseKeys(text: String): List<PublicKey> = text.lines()
            .filter { it.isNotBlank() && !it.startsWith("#") }
            .map { line ->
                val raw = Base64.getDecoder().decode(line.substringBefore(' '))
                KeyFactory.getInstance("Ed25519").generatePublic(X509EncodedKeySpec(X509_PREFIX + raw))
            }

        private fun verifies(key: PublicKey, data: ByteArray, signature: ByteArray): Boolean = runCatching {
            Signature.getInstance("Ed25519").run {
                initVerify(key)
                update(data)
                verify(signature)
            }
        }.getOrDefault(false)
    }
}
