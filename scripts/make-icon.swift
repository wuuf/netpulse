// Erzeugt assets/icon.iconset und assets/icon.ico: swift scripts/make-icon.swift
import AppKit

func png(_ px: Int) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let s = CGFloat(px)
    let tile = NSRect(x: s * 0.08, y: s * 0.08, width: s * 0.84, height: s * 0.84)
    NSColor(srgbRed: 0.09, green: 0.13, blue: 0.22, alpha: 1).setFill()
    NSBezierPath(roundedRect: tile, xRadius: s * 0.19, yRadius: s * 0.19).fill()
    func arrow(_ cx: CGFloat, up: Bool, _ color: NSColor) {
        let path = NSBezierPath()
        path.lineWidth = s * 0.075
        path.lineCapStyle = .round
        path.lineJoinStyle = .round
        let tip = up ? s * 0.70 : s * 0.30, tail = up ? s * 0.30 : s * 0.70
        let back = up ? tip - s * 0.14 : tip + s * 0.14
        path.move(to: NSPoint(x: cx, y: tail)); path.line(to: NSPoint(x: cx, y: tip))
        path.move(to: NSPoint(x: cx - s * 0.12, y: back)); path.line(to: NSPoint(x: cx, y: tip))
        path.line(to: NSPoint(x: cx + s * 0.12, y: back))
        color.setStroke(); path.stroke()
    }
    arrow(s * 0.34, up: false, NSColor(srgbRed: 0.31, green: 0.82, blue: 0.77, alpha: 1))
    arrow(s * 0.66, up: true, NSColor(srgbRed: 1.0, green: 0.70, blue: 0.33, alpha: 1))
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

let set = URL(fileURLWithPath: "assets/icon.iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
for base in [16, 32, 128, 256, 512] {
    try png(base).write(to: set.appendingPathComponent("icon_\(base)x\(base).png"))
    try png(base * 2).write(to: set.appendingPathComponent("icon_\(base)x\(base)@2x.png"))
}

func le(_ value: Int, _ bytes: Int) -> [UInt8] { (0..<bytes).map { UInt8((value >> (8 * $0)) & 255) } }
let sizes = [16, 24, 32, 48, 256], images = sizes.map(png)
var ico = Data(le(0, 2) + le(1, 2) + le(sizes.count, 2)), offset = 6 + 16 * sizes.count
for (size, image) in zip(sizes, images) {
    ico.append(contentsOf: [UInt8(size & 255), UInt8(size & 255), 0, 0] + le(1, 2) + le(32, 2) + le(image.count, 4) + le(offset, 4))
    offset += image.count
}
images.forEach { ico.append($0) }
try ico.write(to: URL(fileURLWithPath: "assets/icon.ico"))
