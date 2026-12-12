// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
// The sync file on Android: pick it with the system picker (Google Drive, Files, any provider),
// keep the permission across restarts, and copy it to or from a private local file. Only the
// app's Rust side calls this (the web page has no permission for it), and every local path must
// be inside the app's own data folder.
package app.ctrlaltnotes.files

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream

@InvokeArg
class PickArgs {
  var create: Boolean = false
  var fileName: String? = null
}

@InvokeArg
class CopyArgs {
  lateinit var uri: String
  lateinit var path: String
}

@InvokeArg
class UriArgs {
  lateinit var uri: String
}

@TauriPlugin
class FilesPlugin(private val activity: Activity) : Plugin(activity) {
  // same cap as the sync engine (MAX_BUNDLE_BYTES)
  private val maxBytes = 1024L * 1024L * 1024L
  private val rw = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION

  @Command
  fun pick(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(PickArgs::class.java)
      val intent = Intent(if (args.create) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT)
      intent.addCategory(Intent.CATEGORY_OPENABLE)
      intent.type = if (args.create) "application/octet-stream" else "*/*"
      if (args.create) intent.putExtra(Intent.EXTRA_TITLE, args.fileName ?: "ctrlaltnotes.canb")
      intent.addFlags(rw or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
      startActivityForResult(invoke, intent, "pickResult")
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not open the file picker")
    }
  }

  @ActivityCallback
  fun pickResult(invoke: Invoke, result: ActivityResult) {
    try {
      val ret = JSObject()
      val uri = result.data?.data
      if (result.resultCode != Activity.RESULT_OK || uri == null) {
        invoke.resolve(ret) // cancelled: no uri
        return
      }
      // keep read and write access after the app restarts
      activity.contentResolver.takePersistableUriPermission(uri, rw)
      ret.put("uri", uri.toString())
      ret.put("name", displayName(uri))
      invoke.resolve(ret)
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not use the chosen file")
    }
  }

  @Command
  fun copyIn(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(CopyArgs::class.java)
      val dest = privateFile(args.path)
      val tmp = File(dest.parentFile, dest.name + ".part")
      var total = 0L
      val input: InputStream = activity.contentResolver.openInputStream(Uri.parse(args.uri))
        ?: throw Exception("the sync file cannot be read")
      input.use { inp ->
        FileOutputStream(tmp).use { out ->
          val buf = ByteArray(64 * 1024)
          while (true) {
            val n = inp.read(buf)
            if (n < 0) break
            total += n
            if (total > maxBytes) throw Exception("the sync file is too large")
            out.write(buf, 0, n)
          }
          out.fd.sync()
        }
      }
      val ret = JSObject()
      if (total == 0L) {
        // a new, empty document: there is nothing to merge yet
        tmp.delete()
        dest.delete()
        ret.put("exists", false)
      } else {
        if (!tmp.renameTo(dest)) throw Exception("could not store the local copy")
        ret.put("exists", true)
      }
      invoke.resolve(ret)
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not read the sync file")
    }
  }

  @Command
  fun copyOut(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(CopyArgs::class.java)
      val src = privateFile(args.path)
      if (!src.isFile) throw Exception("nothing to write")
      if (src.length() > maxBytes) throw Exception("the sync file is too large")
      val uri = Uri.parse(args.uri)
      // "wt" replaces the contents; some providers only offer "w"
      val output: OutputStream = try {
        activity.contentResolver.openOutputStream(uri, "wt")
      } catch (_: Exception) {
        null
      } ?: activity.contentResolver.openOutputStream(uri, "w")
        ?: throw Exception("the sync file cannot be written")
      output.use { out -> src.inputStream().use { it.copyTo(out, 64 * 1024) } }
      invoke.resolve(JSObject())
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not write the sync file")
    }
  }

  @Command
  fun release(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(UriArgs::class.java)
      activity.contentResolver.releasePersistableUriPermission(Uri.parse(args.uri), rw)
    } catch (_: Exception) {
      // already gone: nothing to give back
    }
    invoke.resolve(JSObject())
  }

  private fun privateFile(path: String): File {
    val f = File(path).canonicalFile
    val root = activity.dataDir.canonicalFile
    if (!f.path.startsWith(root.path + File.separator)) throw Exception("path outside the app's data")
    return f
  }

  private fun displayName(uri: Uri): String {
    try {
      activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) {
          val name = c.getString(0)
          if (!name.isNullOrBlank()) return name
        }
      }
    } catch (_: Exception) {
    }
    return "ctrlaltnotes.canb"
  }
}
