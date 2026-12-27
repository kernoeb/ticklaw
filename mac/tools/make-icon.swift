// Draws the Ticklaw app icon and writes an .iconset.
//
//   swift tools/make-icon.swift AppIcon.iconset
//
// A round watch with the mascot on its screen, laid out on a 1024 grid.

import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

// macOS icons sit inside their canvas: an 824 pt body on a 1024 pt grid.
let grid: CGFloat = 1024
let bodyInset: CGFloat = 100
let bodyRadius: CGFloat = 185
let centre = grid / 2

let groundTop = CGColor(red: 0.078, green: 0.118, blue: 0.110, alpha: 1)
let groundBottom = CGColor(red: 0.039, green: 0.059, blue: 0.055, alpha: 1)
let screen = CGColor(red: 0.027, green: 0.039, blue: 0.035, alpha: 1)
let markTop = CGColor(red: 0.604, green: 0.910, blue: 0.773, alpha: 1)
let markBottom = CGColor(red: 0.345, green: 0.690, blue: 0.545, alpha: 1)
let haze = CGColor(red: 0.435, green: 0.749, blue: 0.608, alpha: 1)  // the watch's mint, #6FBF9B

let ringRadius: CGFloat = 290
let ringWidth: CGFloat = 60
let strapWidth: CGFloat = 330

// The same shape as Creature.java on the watch: 16 by 10 blocks, with holes for eyes.
let mascot = [
    "..############..",
    "..############..",
    "..##.######.##..",
    "..##.######.##..",
    "################",
    "################",
    "..############..",
    "..############..",
    "...#.#....#.#...",
    "...#.#....#.#...",
]
let block: CGFloat = 26

func gradient(_ colors: [CGColor]) -> CGGradient {
    CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors as CFArray, locations: nil)!
}

/// Fills a shape with a top-to-bottom gradient.
func paint(_ context: CGContext, _ path: CGPath, _ colors: [CGColor], from top: CGFloat, to bottom: CGFloat) {
    context.saveGState()
    context.addPath(path)
    context.clip()
    context.drawLinearGradient(
        gradient(colors), start: CGPoint(x: 0, y: top), end: CGPoint(x: 0, y: bottom),
        options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
    )
    context.restoreGState()
}

func circle(_ radius: CGFloat) -> CGPath {
    CGPath(ellipseIn: CGRect(x: centre - radius, y: centre - radius, width: radius * 2, height: radius * 2), transform: nil)
}

func mascotPath() -> CGPath {
    let left = centre - CGFloat(mascot[0].count) * block / 2
    let top = centre + CGFloat(mascot.count) * block / 2
    let path = CGMutablePath()
    for (row, line) in mascot.enumerated() {
        for (column, cell) in line.enumerated() where cell == "#" {
            path.addRect(CGRect(x: left + CGFloat(column) * block, y: top - CGFloat(row + 1) * block, width: block, height: block))
        }
    }
    return path
}

func render(_ pixels: Int) -> CGImage {
    let context = CGContext(
        data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!
    context.scaleBy(x: CGFloat(pixels) / grid, y: CGFloat(pixels) / grid)

    let body = CGRect(x: bodyInset, y: bodyInset, width: grid - bodyInset * 2, height: grid - bodyInset * 2)
    let tile = CGPath(roundedRect: body, cornerWidth: bodyRadius, cornerHeight: bodyRadius, transform: nil)
    let middle = CGPoint(x: centre, y: centre)
    context.saveGState()
    context.addPath(tile)
    context.clip()
    paint(context, tile, [groundTop, groundBottom], from: body.maxY, to: body.minY)
    context.drawRadialGradient(
        gradient([haze.copy(alpha: 0.22)!, haze.copy(alpha: 0)!]),
        startCenter: middle, startRadius: 200, endCenter: middle, endRadius: 520, options: [.drawsBeforeStartLocation]
    )
    // The strap runs off the tile, behind the case.
    context.setFillColor(haze.copy(alpha: 0.28)!)
    context.fill(CGRect(x: centre - strapWidth / 2, y: body.minY, width: strapWidth, height: body.height))
    context.restoreGState()

    context.addPath(circle(ringRadius))
    context.setFillColor(screen)
    context.fillPath()
    let ring = circle(ringRadius).copy(strokingWithWidth: ringWidth, lineCap: .butt, lineJoin: .miter, miterLimit: 10)
    let edge = ringRadius + ringWidth / 2
    paint(context, ring, [markTop, markBottom], from: centre + edge, to: centre - edge)

    // Antialiased neighbours leave hairlines between the blocks.
    context.setShouldAntialias(pixels < 128)
    paint(context, mascotPath(), [markTop, markBottom], from: centre + edge, to: centre - edge)
    context.setShouldAntialias(true)

    context.addPath(tile)
    context.setStrokeColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.09))
    context.setLineWidth(3)
    context.strokePath()
    return context.makeImage()!
}

func write(_ image: CGImage, to url: URL) {
    guard let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        fatalError("cannot write \(url.path)")
    }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else { fatalError("cannot finalize \(url.path)") }
}

let output = URL(filePath: CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "AppIcon.iconset")
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)

// The set iconutil expects: each point size at 1x and 2x.
for points in [16, 32, 128, 256, 512] {
    write(render(points), to: output.appending(path: "icon_\(points)x\(points).png"))
    write(render(points * 2), to: output.appending(path: "icon_\(points)x\(points)@2x.png"))
}
