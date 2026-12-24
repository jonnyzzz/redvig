package dev.redvig.intellij

import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.Signature
import java.util.UUID

/** Makes requests as redvig does. Every field can be made wrong. */
internal class Signer(val keys: KeyPair = KeyPairGenerator.getInstance("Ed25519").generateKeyPair()) {
    fun request(
        className: String,
        jar: ByteArray,
        pid: Long = ProcessHandle.current().pid(),
        time: Long = System.currentTimeMillis(),
        nonce: String = UUID.randomUUID().toString(),
        arguments: String = "",
        changeHeader: (ByteArray) -> Unit = {},
        sent: ByteArray = jar,
    ): ByteArray {
        val hash = MessageDigest.getInstance("SHA-256").digest(jar).joinToString("") { "%02x".format(it) }
        val header = "pid=$pid\ntime=$time\nnonce=$nonce\nclass=$className\njar=${jar.size} $hash\n$arguments".toByteArray()
        val signature = Signature.getInstance("Ed25519").run {
            initSign(keys.private)
            update(header)
            sign()
        }
        changeHeader(header)
        val bytes = ByteArrayOutputStream()
        DataOutputStream(bytes).apply {
            write(RequestReader.MAGIC.toByteArray())
            write(signature)
            writeInt(header.size)
            write(header)
            write(sent)
        }
        return bytes.toByteArray()
    }
}
