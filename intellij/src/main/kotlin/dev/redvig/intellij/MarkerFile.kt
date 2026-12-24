package dev.redvig.intellij

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.nio.file.attribute.PosixFilePermissions
import kotlin.io.path.deleteIfExists
import kotlin.io.path.isDirectory
import kotlin.io.path.listDirectoryEntries
import kotlin.io.path.name
import kotlin.io.path.writeText

/**
 * The port file: `~/.redvig/ide/<pid>.json`, one per running IDE. The CLI lists this directory to
 * find IDEs, and connects to the `socket` it names. See specs/intellij/plugin.md.
 *
 * It appears atomically (written to a temporary file, then moved), so readers never see half of it.
 */
internal class MarkerFile(private val directory: Path, private val pid: Long) {
    val file: Path = directory.resolve("$pid.json")

    fun write(json: String) {
        privateDirectory(directory)
        deleteStale()
        val tmp = directory.resolve("$pid.json.tmp")
        tmp.deleteIfExists()
        tmp.writeText(json)
        ownerOnly(tmp, directory = false)
        Files.move(tmp, file, ATOMIC_MOVE, REPLACE_EXISTING)
    }

    fun delete() {
        file.deleteIfExists()
    }

    /** Deletes the files of IDE processes that are gone, for example after a crash. */
    private fun deleteStale() {
        for (entry in directory.listDirectoryEntries()) {
            val match = NAME.matchEntire(entry.name) ?: continue
            val pid = match.groupValues[1].toLongOrNull() ?: continue
            if (pid == this.pid || entry.isDirectory()) continue
            if (ProcessHandle.of(pid).isEmpty) entry.deleteIfExists()
        }
    }

    private companion object {
        val NAME = Regex("""^(\d+)\.(json|json\.tmp|sock)$""")
    }
}

/** Creates [directory] if needed, and makes it accessible to the owner only. */
internal fun privateDirectory(directory: Path): Path {
    Files.createDirectories(directory)
    ownerOnly(directory, directory = true)
    return directory
}

/** On Windows, the profile directory already keeps other users out. */
internal fun ownerOnly(path: Path, directory: Boolean) {
    if ("posix" in path.fileSystem.supportedFileAttributeViews()) {
        Files.setPosixFilePermissions(path, PosixFilePermissions.fromString(if (directory) "rwx------" else "rw-------"))
    }
}
