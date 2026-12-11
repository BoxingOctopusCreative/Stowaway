// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Draws the background of the DMG window: 660×340 points, in the icon's
// colours, with a dotted path from where Stowaway.app sits to where
// Applications sits. The icon positions are set in scripts/release/dmg-settings.py
// and must match the constants below.
//
//   swift scripts/icon/make-dmg-background.swift <out.png> <scale>

import AppKit

let args = Array(CommandLine.arguments.dropFirst())
let out = args.first ?? "dmg-background.png"
let scale = CGFloat(Double(args.count > 1 ? args[1] : "1") ?? 1)

let W: CGFloat = 660
let H: CGFloat = 340
// Icon centres, in points from the top left (dmg-settings.py).
let app = CGPoint(x: 170, y: 185)
let apps = CGPoint(x: 490, y: 185)

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
        green: CGFloat((hex >> 8) & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255,
        alpha: a)
}

let space = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(
    data: nil, width: Int(W * scale), height: Int(H * scale), bitsPerComponent: 8, bytesPerRow: 0,
    space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
ctx.translateBy(x: 0, y: H * scale)
ctx.scaleBy(x: scale, y: -scale)

// A pale sky, lighter at the top. Light, so Finder's dark icon labels read.
let sky = CGGradient(
    colorsSpace: space, colors: [rgb(0xF5F8FC), rgb(0xDDE6F2)] as CFArray, locations: nil)!
ctx.drawLinearGradient(sky, start: .zero, end: CGPoint(x: 0, y: H), options: [])

// A thin menu bar along the top, with the « chevron and three items, as on the icon.
ctx.setFillColor(rgb(0xFFFFFF, 0.9))
ctx.fill(CGRect(x: 0, y: 0, width: W, height: 26))
ctx.setFillColor(rgb(0x22304A, 0.10))
ctx.fill(CGRect(x: 0, y: 26, width: W, height: 1))
let dark = rgb(0x22304A, 0.55)
ctx.setFillColor(dark)
for (x, w) in [(CGFloat(560), CGFloat(16)), (584, 16), (608, 30)] {
    ctx.addPath(CGPath(roundedRect: CGRect(x: x, y: 7, width: w, height: 12), cornerWidth: 4, cornerHeight: 4, transform: nil))
}
ctx.fillPath()
ctx.setStrokeColor(dark)
ctx.setLineWidth(2.5)
ctx.setLineCap(.round)
ctx.setLineJoin(.round)
for dx: CGFloat in [0, 9] {
    ctx.move(to: CGPoint(x: 548 + dx - 12, y: 7))
    ctx.addLine(to: CGPoint(x: 542 + dx - 12, y: 13))
    ctx.addLine(to: CGPoint(x: 548 + dx - 12, y: 19))
}
ctx.strokePath()

// The dotted path from the app to Applications, arching over the gap.
ctx.setStrokeColor(rgb(0x2F5A92, 0.55))
ctx.setLineWidth(5)
ctx.setLineDash(phase: 0, lengths: [0.1, 14])
let from = CGPoint(x: app.x + 70, y: app.y - 14)
let to = CGPoint(x: apps.x - 74, y: apps.y - 14)
ctx.move(to: from)
ctx.addQuadCurve(to: to, control: CGPoint(x: (from.x + to.x) / 2, y: app.y - 90))
ctx.strokePath()
ctx.setLineDash(phase: 0, lengths: [])

// Arrowhead at the end of the path, pointing down and right into Applications.
ctx.saveGState()
ctx.translateBy(x: to.x, y: to.y)
ctx.rotate(by: 0.62)
ctx.move(to: CGPoint(x: 6, y: 0))
ctx.addLine(to: CGPoint(x: -10, y: -9))
ctx.addLine(to: CGPoint(x: -10, y: 9))
ctx.closePath()
ctx.setFillColor(rgb(0x2F5A92, 0.75))
ctx.fillPath()
ctx.restoreGState()

// Words, drawn with AppKit in a flipped graphics context.
let ns = NSGraphicsContext(cgContext: ctx, flipped: true)
NSGraphicsContext.current = ns

func text(_ s: String, _ size: CGFloat, _ weight: NSFont.Weight, _ color: NSColor, centredAt y: CGFloat) {
    let para = NSMutableParagraphStyle()
    para.alignment = .center
    let attrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: size, weight: weight),
        .foregroundColor: color,
        .paragraphStyle: para,
    ]
    let str = NSAttributedString(string: s, attributes: attrs)
    let h = str.size().height
    str.draw(in: CGRect(x: 0, y: y - h / 2, width: W, height: h))
}

let ink = NSColor(srgbRed: 0x22 / 255.0, green: 0x30 / 255.0, blue: 0x4A / 255.0, alpha: 1)
text("Drag Stowaway into Applications", 17, .semibold, ink, centredAt: 66)

NSGraphicsContext.current = nil

let image = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: image)
rep.size = NSSize(width: W, height: H)  // 72 dpi at 1x, 144 at 2x
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
print("wrote \(out)")
