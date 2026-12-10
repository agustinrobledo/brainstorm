// Draws the app icon: the dark Blueprint page seen up close, a blue tile with
// a faint white grid and two white cards on it. Run by scripts/icon.sh, which
// turns the PNGs into crates/brain-app/assets/icon/AppIcon.icns.
//
//     swift scripts/icon.swift <out.iconset>
//
// The artwork is laid out on a 56-unit tile, the size it was first drawn at.
// Each PNG is drawn at its own pixel size, not scaled down from the largest,
// so grid lines and card edges land on whole pixels and stay sharp.
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

// Apple's macOS icon grid: on a 1024 canvas, an 824 tile with a 185.4 corner
// radius, centered, the margin left for the drop shadow.
let canvas = 1024.0
let tileSide = 824.0
let tileRadius = 185.4

// The tile in its own units, and the Blueprint page from crates/brain-app/src/backdrop.rs.
let units = 56.0
let page = rgb(0x1d3fcf)
// A white grid line every 9 units. At 56 points it was a 1 point hairline;
// scaled up that turns into a bar, so lines are thinner than a unit, and never
// under a pixel.
let gridStep = 9.0
let gridWeight = 0.6
let gridAlpha = 0.35
// Two cards, 20 by 14 with a 3 unit radius: (left, top) on the tile.
let cards = [(10.0, 12.0), (28.0, 30.0)]
let cardSize = (20.0, 14.0)
let cardRadius = 3.0

func rgb(_ hex: UInt32, _ alpha: Double = 1) -> CGColor {
    CGColor(
        srgbRed: Double((hex >> 16) & 0xff) / 255, green: Double((hex >> 8) & 0xff) / 255,
        blue: Double(hex & 0xff) / 255, alpha: alpha)
}

/// A rounded rectangle with continuous corners, as macOS draws its icon tiles:
/// the curve eases into the straight edge instead of meeting it at a circle's
/// tangent. Figma's corner smoothing at 60%, which matches Apple's shape.
func squircle(_ r: CGRect, radius: Double, smoothing s: Double = 0.6) -> CGPath {
    let radius = min(radius, min(r.width, r.height) / 2 / (1 + s))
    let p = (1 + s) * radius
    let arcMeasure = 90 * (1 - s) * .pi / 180
    let arcSection = sin(arcMeasure / 2) * radius * 2.0.squareRoot()
    let alpha = (.pi / 2 - arcMeasure) / 2
    let beta = 45 * s * .pi / 180
    let c = radius * tan(alpha / 2) * cos(beta)
    let d = c * tan(beta)
    let b = (p - arcSection - c - d) / 3
    let a = 2 * b

    // One corner, drawn for the top right in a frame where x runs along the
    // edge we arrive on and y along the one we leave on; `map` turns it.
    let path = CGMutablePath()
    func corner(_ map: (Double, Double) -> CGPoint, first: Bool) {
        if first { path.move(to: map(p, 0)) } else { path.addLine(to: map(p, 0)) }
        path.addCurve(to: map(p - a - b - c, d), control1: map(p - a, 0), control2: map(p - a - b, 0))
        // The arc between the two curves, around the corner's circle.
        let center = (radius, radius)
        let start = atan2(d - center.1, (p - a - b - c) - center.0)
        let end = atan2((p - a - b - c) - center.1, d - center.0)
        let steps = 24
        for i in 1...steps {
            let t = start + (end - start) * Double(i) / Double(steps)
            path.addLine(to: map(center.0 + radius * cos(t), center.1 + radius * sin(t)))
        }
        path.addCurve(to: map(0, p), control1: map(0, p - a - b), control2: map(0, p - a))
    }
    // (u, v) is the distance from the corner along the arriving edge and the leaving one.
    corner({ u, v in CGPoint(x: r.maxX - u, y: r.minY + v) }, first: true)  // top right, going down
    corner({ u, v in CGPoint(x: r.maxX - v, y: r.maxY - u) }, first: false) // bottom right, going left
    corner({ u, v in CGPoint(x: r.minX + u, y: r.maxY - v) }, first: false) // bottom left, going up
    corner({ u, v in CGPoint(x: r.minX + v, y: r.minY + u) }, first: false) // top left, going right
    path.closeSubpath()
    return path
}

/// Draws the icon `px` pixels square.
func draw(px: Int) -> CGImage {
    let size = Double(px)
    let ctx = CGContext(
        data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    // y down, like the CSS the icon came from.
    ctx.translateBy(x: 0, y: size)
    ctx.scaleBy(x: 1, y: -1)

    let k = size / canvas
    let side = tileSide * k
    let origin = (size - side) / 2
    let tile = CGRect(x: origin, y: origin, width: side, height: side)
    let unit = side / units
    // A tile coordinate in pixels, on a whole pixel.
    func snap(_ u: Double) -> Double { (origin + u * unit).rounded() }

    // The tile, and its shadow on the canvas below it.
    let outline = squircle(tile, radius: tileRadius * k)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -10 * k), blur: 20 * k, color: rgb(0x000000, 0.3))
    ctx.addPath(outline)
    ctx.setFillColor(page)
    ctx.fillPath()
    ctx.restoreGState()

    // The grid, clipped to the tile. The lines that would hug the tile's
    // edges are left out, so it sits evenly inside them. Below 4 pixels a cell
    // turns to mesh, so small sizes keep every other line.
    ctx.saveGState()
    ctx.addPath(outline)
    ctx.clip()
    let step = gridStep * unit < 4 ? gridStep * 2 : gridStep
    let line = max(1, (gridWeight * unit).rounded())
    ctx.setFillColor(rgb(0xffffff, gridAlpha))
    var at = step
    while at <= units - gridStep {
        let edge = snap(at)
        ctx.fill(CGRect(x: edge, y: tile.minY, width: line, height: side))
        ctx.fill(CGRect(x: tile.minX, y: edge, width: side, height: line))
        at += step
    }
    ctx.restoreGState()

    // The cards, edges on whole pixels.
    ctx.setFillColor(rgb(0xffffff))
    for (left, top) in cards {
        let x = snap(left), y = snap(top)
        let rect = CGRect(x: x, y: y, width: snap(left + cardSize.0) - x, height: snap(top + cardSize.1) - y)
        let r = min(cardRadius * unit, rect.height / 2)
        ctx.addPath(CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil))
        ctx.fillPath()
    }
    return ctx.makeImage()!
}

func write(_ image: CGImage, to url: URL) {
    let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, image, nil)
    guard CGImageDestinationFinalize(dest) else { fatalError("could not write \(url.path)") }
}

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write("usage: swift scripts/icon.swift <out.iconset>\n".data(using: .utf8)!)
    exit(2)
}
let out = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    write(draw(px: points), to: out.appendingPathComponent("icon_\(points)x\(points).png"))
    write(draw(px: points * 2), to: out.appendingPathComponent("icon_\(points)x\(points)@2x.png"))
}
