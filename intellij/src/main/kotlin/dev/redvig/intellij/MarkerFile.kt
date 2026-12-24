package dev.redvig.intellij

import java.nio.file.FileAlreadyExistsException
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.nio.file.attribute.PosixFilePermissions
import kotlin.io.path.deleteIfExists
import kotlin.io.path.isRegularFile
import kotlin.io.path.listDirectoryEntries
import kotlin.io.path.name
import kotlin.io.path.writeText

/**
 * The port file: `~/.redvig/ide/<pid>.json`, one per running IDE. The CLI lists this directory to
 * find IDEs, reads `url` and `token`, and calls the API. See specs/intellij/plugin.md.
 *
 * The file holds the API token, so on POSIX file systems it is readable by the owner only. It
 * appears atomically (written to a temporary file, then moved), so readers never see half of it.
 */
internal class MarkerFile(private val directory: Path, private val pid: Long) {
    val file: Path = directory.resolve("$pid.json")

    fun write(json: String) {
        Files.createDirectories(directory)
        deleteStale()
        val tmp = directory.resolve("$pid.json.tmp")
        tmp.deleteIfExists()
        createOwnerOnly(tmp)
        tmp.writeText(json)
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
            if (pid == this.pid || !entry.isRegularFile()) continue
            if (ProcessHandle.of(pid).isEmpty) entry.deleteIfExists()
        }
    }

    private fun createOwnerOnly(path: Path) {
        try {
            if ("posix" in path.fileSystem.supportedFileAttributeViews()) {
                Files.createFile(path, PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rw-------")))
            } else {
                Files.createFile(path)
            }
        } catch (_: FileAlreadyExistsException) {
            // Another start raced us; the write below replaces the content.
        }
    }

    private companion object {
        val NAME = Regex("""^(\d+)\.json(\.tmp)?$""")
    }
}
