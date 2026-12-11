// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Draws Stowaway's app icon: menu bar items dropping into a crate, stowed
// away. Writes a 1024×1024 PNG.
//
//   swift scripts/icon/make-icon.swift <out.png>
//
// scripts/icon/make-icon.sh turns it into assets/AppIcon.icns.

import AppKit

let out = CommandLine.arguments.dropFirst().first ?? "AppIcon.png"
let S: CGFloat = 1024

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
        green: CGFloat((hex >> 8) & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255,
        alpha: a)
}

let space = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(
    data: nil, width: Int(S), height: Int(S), bitsPerComponent: 8, bytesPerRow: 0,
    space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
// Top-left origin, like a drawing program.
ctx.translateBy(x: 0, y: S)
ctx.scaleBy(x: 1, y: -1)

func linear(_ colors: [CGColor], from a: CGPoint, to b: CGPoint) {
    let g = CGGradient(colorsSpace: space, colors: colors as CFArray, locations: nil)!
    ctx.drawLinearGradient(g, start: a, end: b, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
}

func rounded(_ r: CGRect, _ radius: CGFloat) -> CGPath {
    CGPath(roundedRect: r, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

// macOS icon grid: an 824 pt body centred on the 1024 canvas.
let body = CGRect(x: 100, y: 100, width: 824, height: 824)
let bodyPath = rounded(body, 185)

// Soft drop shadow under the body.
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 12), blur: 28, color: rgb(0x000000, 0.35))
ctx.addPath(bodyPath)
ctx.setFillColor(rgb(0x1A2E52))
ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(bodyPath)
ctx.clip()

// Night-sea gradient.
linear([rgb(0x2F5A92), rgb(0x1A3561), rgb(0x0F1F3D)], from: CGPoint(x: 512, y: 100), to: CGPoint(x: 512, y: 924))

// A faint light from the top left.
let glow = CGGradient(colorsSpace: space, colors: [rgb(0xFFFFFF, 0.16), rgb(0xFFFFFF, 0)] as CFArray, locations: [0, 1])!
ctx.drawRadialGradient(glow, startCenter: CGPoint(x: 260, y: 220), startRadius: 0, endCenter: CGPoint(x: 260, y: 220), endRadius: 620, options: [])

// The menu bar.
let bar = CGRect(x: 100, y: 100, width: 824, height: 150)
ctx.setFillColor(rgb(0xF4F6FA, 0.96))
ctx.fill(bar)
ctx.setFillColor(rgb(0x000000, 0.10))
ctx.fill(CGRect(x: 100, y: 248, width: 824, height: 4))

// Items still in the bar, right of the chevron.
let dark = rgb(0x22304A)
for (i, w) in [CGFloat(54), 54, 96].enumerated() {
    let x: CGFloat = [596, 670, 744][i]
    ctx.addPath(rounded(CGRect(x: x, y: 152, width: w, height: 46), 14))
    ctx.setFillColor(dark)
    ctx.fillPath()
}
// The « chevron that hides and shows items.
ctx.setStrokeColor(dark)
ctx.setLineWidth(15)
ctx.setLineCap(.round)
ctx.setLineJoin(.round)
for dx: CGFloat in [0, 34] {
    ctx.move(to: CGPoint(x: 548 + dx, y: 152))
    ctx.addLine(to: CGPoint(x: 524 + dx, y: 175))
    ctx.addLine(to: CGPoint(x: 548 + dx, y: 198))
}
ctx.strokePath()

// The crate: an open box, its mouth seen from slightly above.
let crate = CGRect(x: 360, y: 640, width: 420, height: 230)
let mouth = CGRect(x: crate.minX + 18, y: crate.minY - 54, width: crate.width - 36, height: 70)

// The lid, hinged at the back right and swung open behind the box.
ctx.saveGState()
ctx.translateBy(x: mouth.maxX - 6, y: mouth.minY + 8)
ctx.rotate(by: 1.08)
ctx.setShadow(offset: CGSize(width: 0, height: 6), blur: 14, color: rgb(0x000000, 0.35))
let lid = CGRect(x: -330, y: -78, width: 330, height: 78)
ctx.addPath(rounded(lid, 16))
ctx.setFillColor(rgb(0xC98A44))
ctx.fillPath()
ctx.restoreGState()
ctx.saveGState()
ctx.translateBy(x: mouth.maxX - 6, y: mouth.minY + 8)
ctx.rotate(by: 1.08)
ctx.addPath(rounded(lid, 16))
ctx.clip()
linear([rgb(0xDDA05A), rgb(0xB8732F)], from: CGPoint(x: 0, y: lid.minY), to: CGPoint(x: 0, y: lid.maxY))
ctx.setFillColor(rgb(0x8A5220, 0.5))
ctx.fill(CGRect(x: lid.minX, y: lid.midY - 3, width: lid.width, height: 6))
ctx.setFillColor(rgb(0xA4642A))
ctx.fill(CGRect(x: lid.minX, y: lid.minY, width: 34, height: lid.height))
ctx.fill(CGRect(x: lid.maxX - 34, y: lid.minY, width: 34, height: lid.height))
ctx.restoreGState()

// The inside of the box: back wall in shade.
ctx.saveGState()
ctx.addPath(rounded(mouth, 18))
ctx.clip()
linear([rgb(0x4A2B12), rgb(0x7A4920)], from: CGPoint(x: 0, y: mouth.minY), to: CGPoint(x: 0, y: mouth.maxY))
ctx.restoreGState()

// The path the stowed items take, from the bar down into the box.
ctx.setStrokeColor(rgb(0xFFFFFF, 0.45))
ctx.setLineWidth(9)
ctx.setLineDash(phase: 0, lengths: [2, 26])
ctx.move(to: CGPoint(x: 500, y: 210))
ctx.addCurve(to: CGPoint(x: 560, y: 600), control1: CGPoint(x: 230, y: 300), control2: CGPoint(x: 280, y: 560))
ctx.strokePath()
ctx.setLineDash(phase: 0, lengths: [])

// Three items on their way down, each a little rounded tile. The last is
// already half inside the box; the front of the box is drawn over it.
func tile(_ c: CGPoint, _ size: CGFloat, _ color: CGColor, _ angle: CGFloat) {
    ctx.saveGState()
    ctx.translateBy(x: c.x, y: c.y)
    ctx.rotate(by: angle)
    ctx.setShadow(offset: CGSize(width: 0, height: 6), blur: 10, color: rgb(0x000000, 0.35))
    ctx.addPath(rounded(CGRect(x: -size / 2, y: -size / 2, width: size, height: size), size * 0.28))
    ctx.setFillColor(color)
    ctx.fillPath()
    ctx.restoreGState()
}
tile(CGPoint(x: 318, y: 350), 72, rgb(0x5ED3C3), -0.30)
tile(CGPoint(x: 340, y: 500), 80, rgb(0xFF8A7A), 0.24)
tile(CGPoint(x: 520, y: 618), 90, rgb(0xFFD166), -0.16)

// The front of the box.
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 14), blur: 20, color: rgb(0x000000, 0.4))
ctx.addPath(rounded(crate, 26))
ctx.setFillColor(rgb(0xC9863F))
ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(rounded(crate, 26))
ctx.clip()
linear([rgb(0xE6AA5E), rgb(0xB8732F)], from: CGPoint(x: 0, y: crate.minY), to: CGPoint(x: 0, y: crate.maxY))
// Planks.
ctx.setFillColor(rgb(0x8A5220, 0.5))
for y in stride(from: crate.minY + 76, to: crate.maxY - 10, by: 76) {
    ctx.fill(CGRect(x: crate.minX, y: y, width: crate.width, height: 7))
}
// Top rail, corner posts and a cross brace, a shade darker than the planks.
ctx.setFillColor(rgb(0xA4642A))
ctx.fill(CGRect(x: crate.minX, y: crate.minY, width: crate.width, height: 30))
ctx.fill(CGRect(x: crate.minX, y: crate.minY, width: 44, height: crate.height))
ctx.fill(CGRect(x: crate.maxX - 44, y: crate.minY, width: 44, height: crate.height))
ctx.setStrokeColor(rgb(0xA4642A))
ctx.setLineWidth(34)
ctx.move(to: CGPoint(x: crate.minX + 40, y: crate.maxY - 10))
ctx.addLine(to: CGPoint(x: crate.maxX - 40, y: crate.minY + 40))
ctx.strokePath()
// A highlight along the top edge.
ctx.setFillColor(rgb(0xFFFFFF, 0.18))
ctx.fill(CGRect(x: crate.minX, y: crate.minY, width: crate.width, height: 5))
ctx.restoreGState()

ctx.restoreGState()

// A hairline edge so the icon holds up on light and dark backgrounds.
ctx.addPath(rounded(body.insetBy(dx: 1, dy: 1), 184))
ctx.setStrokeColor(rgb(0xFFFFFF, 0.12))
ctx.setLineWidth(2)
ctx.strokePath()

let image = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: image)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
print("wrote \(out)")
