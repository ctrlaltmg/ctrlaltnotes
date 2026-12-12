// swift-tools-version:5.7
// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
import PackageDescription

let package = Package(
  name: "tauri-plugin-can-files",
  platforms: [.iOS(.v16)],
  products: [
    .library(name: "tauri-plugin-can-files", type: .static, targets: ["tauri-plugin-can-files"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-can-files",
      dependencies: [.byName(name: "Tauri")],
      path: "Sources")
  ]
)
