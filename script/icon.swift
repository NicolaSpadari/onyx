// Draws the app icon: swift script/icon.swift <out.iconset>
// The menu bar glyph (Lucide `circle-dot`) with the background and proportions of the Bolt icon.
import AppKit

let output = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)

func color(_ hex: Int) -> CGColor {
    let channel = { (shift: Int) in CGFloat(hex >> shift & 0xFF) / 255 }
    return CGColor(srgbRed: channel(16), green: channel(8), blue: channel(0), alpha: 1)
}

func circle(_ radius: CGFloat) -> CGRect {
    CGRect(x: 512 - radius, y: 512 - radius, width: radius * 2, height: radius * 2)
}

func draw(_ context: CGContext) {
    context.saveGState()
    context.addPath(CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824),
                           cornerWidth: 186, cornerHeight: 186, transform: nil))
    context.clip()
    let slate = [color(0x484D56), color(0x22262D), color(0x101216)] as CFArray
    let gradient = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: slate, locations: nil)!
    context.drawLinearGradient(gradient, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])
    context.restoreGState()

    // One unit of the 24-unit Lucide grid.
    let unit: CGFloat = 560 / 24
    context.setStrokeColor(color(0xACB2BE))
    context.setFillColor(color(0xACB2BE))
    context.setLineWidth(2 * unit)
    context.strokeEllipse(in: circle(10 * unit))
    context.fillEllipse(in: circle(2 * unit))
}

for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let pixels = points * scale
        let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8,
                                bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.scaleBy(x: CGFloat(pixels) / 1024, y: CGFloat(pixels) / 1024)
        draw(context)
        let image = NSBitmapImageRep(cgImage: context.makeImage()!)
        let suffix = scale == 2 ? "@2x" : ""
        try image.representation(using: .png, properties: [:])!
            .write(to: output.appending(path: "icon_\(points)x\(points)\(suffix).png"))
    }
}
