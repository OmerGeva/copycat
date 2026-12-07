// Writes the macOS icon of each bundle id to <out>/<bundle id>.png.
// Usage: swift icons.swift <out> <bundle id>...
import AppKit

let args = CommandLine.arguments
let out = args[1]
for id in args.dropFirst(2) {
    guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) else {
        print("not installed: \(id)")
        continue
    }
    let icon = NSWorkspace.shared.icon(forFile: url.path)
    var rect = NSRect(x: 0, y: 0, width: 128, height: 128)
    guard let cg = icon.cgImage(forProposedRect: &rect, context: nil, hints: nil),
          let png = NSBitmapImageRep(cgImage: cg).representation(using: .png, properties: [:])
    else { fatalError("cannot render \(id)") }
    try! png.write(to: URL(fileURLWithPath: "\(out)/\(id).png"))
}
