// Cuts the logo's rounded square out of its white background and puts it
// on the macOS icon grid: 824 px shape centred on a clear 1024 px canvas.
import Foundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

let args = CommandLine.arguments
let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: args[1]) as CFURL, nil)!
let image = CGImageSourceCreateImageAtIndex(src, 0, nil)!
let w = image.width, h = image.height
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let info = CGImageAlphaInfo.premultipliedLast.rawValue
let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space, bitmapInfo: info)!
ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
let px = ctx.data!.bindMemory(to: UInt8.self, capacity: w * h * 4)

// The blue of the square, read at a point well inside its top-left corner area.
func at(_ x: Int, _ y: Int) -> (Int, Int, Int) { let i = (y * w + x) * 4; return (Int(px[i]), Int(px[i + 1]), Int(px[i + 2])) }
let blue = at(w / 2, h / 4 - 60)
print("blue", blue)

// Everything joined to the corners that is not the blue is background.
var outside = [Bool](repeating: false, count: w * h)
var stack = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]
let limit = blue.0 + 24
while let (x, y) = stack.popLast() {
    if x < 0 || y < 0 || x >= w || y >= h || outside[y * w + x] { continue }
    if at(x, y).0 <= limit { continue }
    outside[y * w + x] = true
    stack.append((x + 1, y)); stack.append((x - 1, y)); stack.append((x, y + 1)); stack.append((x, y - 1))
}
var minX = w, minY = h, maxX = 0, maxY = 0
for y in 0..<h { for x in 0..<w {
    let i = (y * w + x) * 4
    if outside[y * w + x] {
        // An edge pixel is the blue mixed with white: keep the blue share.
        let t = Double(Int(px[i]) - blue.0) / Double(255 - blue.0)
        let a = max(0, min(1, 1 - t))
        px[i] = UInt8(Double(blue.0) * a); px[i + 1] = UInt8(Double(blue.1) * a); px[i + 2] = UInt8(Double(blue.2) * a); px[i + 3] = UInt8(255 * a)
    }
    if px[i + 3] > 128 { minX = min(minX, x); maxX = max(maxX, x); minY = min(minY, y); maxY = max(maxY, y) }
} }
print("shape", minX, minY, maxX, maxY)
let cut = ctx.makeImage()!.cropping(to: CGRect(x: minX, y: minY, width: maxX - minX + 1, height: maxY - minY + 1))!

let out = CGContext(data: nil, width: 1024, height: 1024, bitsPerComponent: 8, bytesPerRow: 1024 * 4, space: space, bitmapInfo: info)!
out.interpolationQuality = .high
let side = 824.0, sw = Double(cut.width), sh = Double(cut.height)
let scale = side / max(sw, sh)
out.draw(cut, in: CGRect(x: (1024 - sw * scale) / 2, y: (1024 - sh * scale) / 2, width: sw * scale, height: sh * scale))
let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: args[2]) as CFURL, UTType.png.identifier as CFString, 1, nil)!
CGImageDestinationAddImage(dest, out.makeImage()!, nil)
CGImageDestinationFinalize(dest)
