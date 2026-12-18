// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
// iPhone and iPad: the sync file and Face ID / Touch ID unlock. Only the app's Rust side calls
// this plugin (the web page has no permission for it).
//
// Sync file: picked with the system document picker (iCloud Drive, Google Drive, Files…), kept
// as a security-scoped bookmark, and copied to or from a private file inside the app's own
// container through NSFileCoordinator (so cloud providers see a proper read or write).
//
// Face ID / Touch ID: the quick-unlock secret is a Keychain item that only this device can read
// (ThisDeviceOnly: never in a backup or iCloud Keychain), only while a passcode is set, and only
// after Face ID or Touch ID with the faces or fingers enrolled when it was saved
// (.biometryCurrentSet: adding one makes the item unreadable). The passcode is not accepted
// instead.
//
// Handwriting to text: Apple Vision's text recognition (VNRecognizeTextRequest, which reads
// handwriting) on a picture of a drawing's strokes. It runs on the device; nothing is sent
// anywhere, and the picture is only held in memory for the call.
import Foundation
import LocalAuthentication
import Security
import Tauri
import UIKit
import UniformTypeIdentifiers
import Vision
import WebKit

struct PickArgs: Decodable {
  let create: Bool
  let fileName: String?
}

struct CopyArgs: Decodable {
  let uri: String
  let path: String
}

struct UriArgs: Decodable {
  let uri: String
}

struct SealArgs: Decodable {
  let account: String
  let secret: String
}

struct OpenArgs: Decodable {
  let account: String
  let reason: String
  let cancel: String
}

struct AccountArgs: Decodable {
  let account: String
}

struct InkArgs: Decodable {
  let image: String
  let lang: String?
}

private let maxBytes = 1024 * 1024 * 1024  // same cap as the sync engine
private let keychainService = "app.ctrlaltnotes.quick"

class FilesPlugin: Plugin, UIDocumentPickerDelegate {
  private var pending: Invoke?
  private var createdTemp: URL?

  // ---- sync file

  @objc public func pick(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(PickArgs.self)
    DispatchQueue.main.async {
      let picker: UIDocumentPickerViewController
      if args.create {
        // a new, empty file the person places where they like (moved, not copied)
        let name = Self.safeName(args.fileName ?? "ctrlaltnotes.canb")
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        do {
          try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
          let tmp = dir.appendingPathComponent(name)
          try Data().write(to: tmp)
          self.createdTemp = dir
          picker = UIDocumentPickerViewController(forExporting: [tmp], asCopy: false)
        } catch {
          invoke.reject("could not prepare the new file")
          return
        }
      } else {
        picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: false)
      }
      picker.delegate = self
      picker.allowsMultipleSelection = false
      self.pending = invoke
      self.manager.viewController?.present(picker, animated: true)
    }
  }

  public func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
    guard let invoke = pending else { return }
    pending = nil
    cleanTemp()
    guard let url = urls.first else {
      invoke.resolve([:])
      return
    }
    let ok = url.startAccessingSecurityScopedResource()
    defer { if ok { url.stopAccessingSecurityScopedResource() } }
    do {
      let bookmark = try url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
      invoke.resolve(["uri": bookmark.base64EncodedString(), "name": url.lastPathComponent])
    } catch {
      invoke.reject("could not keep access to the chosen file")
    }
  }

  public func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    cleanTemp()
    pending?.resolve([:])
    pending = nil
  }

  private func cleanTemp() {
    if let d = createdTemp { try? FileManager.default.removeItem(at: d) }
    createdTemp = nil
  }

  @objc public func copyIn(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CopyArgs.self)
    DispatchQueue.global(qos: .userInitiated).async {
      do {
        let dest = try Self.privateURL(args.path)
        let src = try Self.resolve(args.uri)
        let ok = src.startAccessingSecurityScopedResource()
        defer { if ok { src.stopAccessingSecurityScopedResource() } }
        var data = Data()
        var failure: Error?
        var coordError: NSError?
        NSFileCoordinator().coordinate(readingItemAt: src, options: [], error: &coordError) { url in
          do {
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            if size > maxBytes { throw NSError(domain: "can", code: 1) }
            data = try Data(contentsOf: url)
          } catch { failure = error }
        }
        if let e = coordError ?? failure.map({ $0 as NSError }) { throw e }
        if data.count > maxBytes { throw NSError(domain: "can", code: 1) }
        if data.isEmpty {
          try? FileManager.default.removeItem(at: dest)
          invoke.resolve(["exists": false])
        } else {
          try data.write(to: dest, options: [.atomic, .completeFileProtection])
          invoke.resolve(["exists": true])
        }
      } catch {
        let e = error as NSError
        invoke.reject("could not read the sync file (\(e.domain) \(e.code))")
      }
    }
  }

  @objc public func copyOut(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CopyArgs.self)
    DispatchQueue.global(qos: .userInitiated).async {
      do {
        let src = try Self.privateURL(args.path)
        let data = try Data(contentsOf: src)
        if data.isEmpty || data.count > maxBytes { throw NSError(domain: "can", code: 1) }
        let dest = try Self.resolve(args.uri)
        let ok = dest.startAccessingSecurityScopedResource()
        defer { if ok { dest.stopAccessingSecurityScopedResource() } }
        var failure: Error?
        var coordError: NSError?
        NSFileCoordinator().coordinate(writingItemAt: dest, options: .forReplacing, error: &coordError) { url in
          do { try data.write(to: url, options: .atomic) } catch { failure = error }
        }
        if let e = coordError ?? failure.map({ $0 as NSError }) { throw e }
        invoke.resolve([:])
      } catch {
        let e = error as NSError
        invoke.reject("could not write the sync file (\(e.domain) \(e.code))")
      }
    }
  }

  @objc public func release(_ invoke: Invoke) throws {
    // bookmarks hold no lasting grant to give back; access is opened and closed per copy
    invoke.resolve([:])
  }

  private static func resolve(_ b64: String) throws -> URL {
    guard let data = Data(base64Encoded: b64) else { throw NSError(domain: "can", code: 2) }
    var stale = false
    return try URL(resolvingBookmarkData: data, options: [], relativeTo: nil, bookmarkDataIsStale: &stale)
  }

  /// Local paths must be inside the app's own container.
  private static func privateURL(_ path: String) throws -> URL {
    let url = URL(fileURLWithPath: path).standardizedFileURL.resolvingSymlinksInPath()
    let root = URL(fileURLWithPath: NSHomeDirectory()).standardizedFileURL.resolvingSymlinksInPath().path
    guard url.path.hasPrefix(root + "/") else { throw NSError(domain: "can", code: 3) }
    return url
  }

  private static func safeName(_ s: String) -> String {
    let bad = CharacterSet(charactersIn: "/\\:*?\"<>|").union(.controlCharacters)
    let n = String(s.unicodeScalars.filter { !bad.contains($0) }.prefix(120))
    return n.isEmpty ? "ctrlaltnotes.canb" : n
  }

  // ---- Face ID / Touch ID

  @objc public func quickStatus(_ invoke: Invoke) {
    let ctx = LAContext()
    var err: NSError?
    let ok = ctx.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &err)
    let kind: String
    switch ctx.biometryType {
    case .faceID: kind = "face"
    case .touchID: kind = "touch"
    default: kind = "none"
    }
    invoke.resolve(["available": ok, "kind": kind])
  }

  @objc public func quickSeal(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SealArgs.self)
    DispatchQueue.global(qos: .userInitiated).async {
      var cfErr: Unmanaged<CFError>?
      guard let access = SecAccessControlCreateWithFlags(
        nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .biometryCurrentSet, &cfErr)
      else {
        invoke.reject("Face ID or Touch ID is not available", code: "unavailable")
        return
      }
      let base: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: keychainService,
        kSecAttrAccount as String: args.account,
      ]
      SecItemDelete(base as CFDictionary)
      var add = base
      add[kSecValueData as String] = Data(args.secret.utf8)
      add[kSecAttrAccessControl as String] = access
      add[kSecAttrSynchronizable as String] = false
      let st = SecItemAdd(add as CFDictionary, nil)
      if st == errSecSuccess {
        invoke.resolve([:])
      } else {
        invoke.reject("could not save to the Keychain (\(st))", code: "unavailable")
      }
    }
  }

  @objc public func quickOpen(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(OpenArgs.self)
    // Two locks, both needing the face or finger: first an explicit biometric check, then the
    // Keychain item, whose access rule (.biometryCurrentSet) the device enforces again with the
    // same check, so there is one prompt. The first lock also holds where a Keychain does not
    // enforce access rules (the Simulator).
    let ctx = LAContext()
    ctx.localizedFallbackTitle = ""  // no passcode button
    ctx.localizedCancelTitle = args.cancel
    ctx.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: args.reason) { ok, err in
      guard ok else {
        switch (err as? LAError)?.code {
        case .userCancel?, .systemCancel?, .appCancel?:
          invoke.reject("cancelled", code: "userCancel")
        default:
          invoke.reject("not recognised", code: "failed")
        }
        return
      }
      let q: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: keychainService,
        kSecAttrAccount as String: args.account,
        kSecReturnData as String: true,
        kSecMatchLimit as String: kSecMatchLimitOne,
        kSecUseAuthenticationContext as String: ctx,
      ]
      var out: CFTypeRef?
      let st = SecItemCopyMatching(q as CFDictionary, &out)
      switch st {
      case errSecSuccess:
        guard let d = out as? Data, let s = String(data: d, encoding: .utf8) else {
          invoke.reject("unreadable", code: "invalidated")
          return
        }
        invoke.resolve(["secret": s])
      case errSecUserCanceled:
        invoke.reject("cancelled", code: "userCancel")
      default:
        // item gone (a face or finger was added, the passcode removed) or not recognised
        invoke.reject("not available (\(st))", code: "invalidated")
      }
    }
  }

  @objc public func quickDelete(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(AccountArgs.self)
    let q: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: keychainService,
      kSecAttrAccount as String: args.account,
    ]
    SecItemDelete(q as CFDictionary)
    invoke.resolve([:])
  }
}

extension FilesPlugin {
  // ---- handwriting to text (on the device)

  @objc public func recognizeText(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(InkArgs.self)
    guard args.image.utf8.count <= 12 * 1024 * 1024,
      let data = Data(base64Encoded: args.image),
      let picture = UIImage(data: data)?.cgImage
    else {
      invoke.reject("not a picture", code: "invalid")
      return
    }
    DispatchQueue.global(qos: .userInitiated).async {
      let req = VNRecognizeTextRequest()
      req.recognitionLevel = .accurate  // the level that reads handwriting
      req.usesLanguageCorrection = true
      let langs = ["en": "en-US", "de": "de-DE", "es": "es-ES", "fr": "fr-FR", "pt": "pt-BR"]
      if let l = args.lang.flatMap({ langs[$0] }) {
        req.recognitionLanguages = l == "en-US" ? [l] : [l, "en-US"]
      }
      do {
        try VNImageRequestHandler(cgImage: picture, options: [:]).perform([req])
      } catch {
        invoke.reject("could not read the handwriting", code: "failed")
        return
      }
      // top to bottom (Vision's y grows upwards); pieces on the same line, left to right
      let found = (req.results ?? []).compactMap { o -> (CGRect, String)? in
        guard let t = o.topCandidates(1).first?.string else { return nil }
        return (o.boundingBox, t)
      }.sorted { $0.0.midY > $1.0.midY }
      var lines: [[(CGRect, String)]] = []
      for f in found {
        if let last = lines.last?.first, abs(last.0.midY - f.0.midY) < min(last.0.height, f.0.height) / 2 {
          lines[lines.count - 1].append(f)
        } else {
          lines.append([f])
        }
      }
      let text = lines.map { $0.sorted { $0.0.minX < $1.0.minX }.map { $0.1 }.joined(separator: " ") }
        .joined(separator: "\n")
      invoke.resolve(["text": text])
    }
  }
}

@_cdecl("init_plugin_can_files")
public func initPlugin() -> Plugin {
  return FilesPlugin()
}
