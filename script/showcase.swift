// Puts two screenshots side by side for link previews: swift script/showcase.swift
import AppKit

func screenshot(_ name: String) -> CGImage {
    NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: "docs/screenshots/\(name).png")))!.cgImage!
}

let (width, height) = (1200, 750)
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
let slate = [CGColor(srgbRed: 0.28, green: 0.30, blue: 0.34, alpha: 1),
             CGColor(srgbRed: 0.06, green: 0.07, blue: 0.09, alpha: 1)] as CFArray
context.drawLinearGradient(CGGradient(colorsSpace: space, colors: slate, locations: nil)!,
                           start: CGPoint(x: 0, y: height), end: .zero, options: [])

let panels = [screenshot("cards"), screenshot("cards-light")]
let gap = (width - panels.reduce(0) { $0 + $1.width }) / (panels.count + 1)
var x = gap
for panel in panels {
    let frame = CGRect(x: x, y: (height - panel.height) / 2, width: panel.width, height: panel.height)
    let path = CGPath(roundedRect: frame, cornerWidth: 12, cornerHeight: 12, transform: nil)
    context.saveGState()
    context.setShadow(offset: CGSize(width: 0, height: -8), blur: 30, color: CGColor(gray: 0, alpha: 0.5))
    context.addPath(path)
    context.fillPath()
    context.restoreGState()
    context.saveGState()
    context.addPath(path)
    context.clip()
    context.draw(panel, in: frame)
    context.restoreGState()
    x += panel.width + gap
}
try NSBitmapImageRep(cgImage: context.makeImage()!).representation(using: .png, properties: [:])!
    .write(to: URL(fileURLWithPath: "docs/showcase.png"))
