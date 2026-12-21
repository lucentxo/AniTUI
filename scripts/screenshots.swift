#!/usr/bin/env swift
// Regenerates the README screenshots in .assets/ (macOS only).
// Run from the repo root: ./scripts/screenshots.swift
// Step 1: the ignored `dump_screenshots` test renders each screen with real AniList data and writes
//         target/screenshots/frames.json (cells, colors, Kitty image placements) plus the artwork.
// Step 2: this script draws those cells into a macOS-style window and pastes the artwork crisply.

import AppKit
import CoreGraphics
import CoreText
import Foundation

guard FileManager.default.fileExists(atPath: "Cargo.toml") else {
    FileHandle.standardError.write("Run from the repo root: ./scripts/screenshots.swift\n".data(using: .utf8)!)
    exit(1)
}
let cargo = Process()
cargo.executableURL = URL(fileURLWithPath: "/usr/bin/env")
cargo.arguments = ["cargo", "test", "--release", "--quiet", "dump_screenshots", "--", "--ignored"]
try cargo.run()
cargo.waitUntilExit()
guard cargo.terminationStatus == 0 else { exit(cargo.terminationStatus) }

struct Cell: Decodable {
    let s: String
    let fg: [UInt8]
    let bg: [UInt8]
    let b: Bool
}

struct ImagePlacement: Decodable {
    let path: String
    let x: Int
    let y: Int
    let width: Int
    let height: Int
}

struct FrameDump: Decodable {
    let name: String
    let width: Int
    let height: Int
    let rows: [[Cell]]
    let images: [ImagePlacement]?
}

let framesPath = "target/screenshots/frames.json"
let outDir = ".assets"

let data = try Data(contentsOf: URL(fileURLWithPath: framesPath))
let frames = try JSONDecoder().decode([FrameDump].self, from: data)

func cgColor(_ rgb: [UInt8], alpha: CGFloat = 1.0) -> CGColor {
    CGColor(
        srgbRed: CGFloat(rgb[0]) / 255.0,
        green: CGFloat(rgb[1]) / 255.0,
        blue: CGFloat(rgb[2]) / 255.0,
        alpha: alpha
    )
}

let bgRgb: [UInt8] = [24, 22, 38]
let scale: CGFloat = 2.0
let fontSize: CGFloat = 14.0
let cellW: CGFloat = 8.5
let cellH: CGFloat = 18.0
let padX: CGFloat = 18.0
let padBottom: CGFloat = 16.0
let titleBarH: CGFloat = 34.0

let regularFont = NSFont(name: "Menlo-Regular", size: fontSize) ?? NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
let boldFont = NSFont(name: "Menlo-Bold", size: fontSize) ?? NSFont.monospacedSystemFont(ofSize: fontSize, weight: .bold)

for frame in frames {
    let imgW = ceil(CGFloat(frame.width) * cellW + padX * 2)
    let imgH = ceil(CGFloat(frame.height) * cellH + titleBarH + padBottom)
    let pxW = Int(imgW * scale)
    let pxH = Int(imgH * scale)

    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pxW,
        pixelsHigh: pxH,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    )!
    rep.size = NSSize(width: imgW, height: imgH)

    NSGraphicsContext.saveGraphicsState()
    let nsCtx = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = nsCtx
    let ctx = nsCtx.cgContext

    // Window rounded background
    let windowRect = CGRect(x: 0, y: 0, width: imgW, height: imgH)
    let path = CGPath(roundedRect: windowRect, cornerWidth: 12, cornerHeight: 12, transform: nil)
    ctx.addPath(path)
    ctx.clip()

    ctx.setFillColor(cgColor(bgRgb))
    ctx.fill(windowRect)

    // Title bar
    let titleRect = CGRect(x: 0, y: imgH - titleBarH, width: imgW, height: titleBarH)
    ctx.setFillColor(CGColor(srgbRed: 20/255, green: 18/255, blue: 32/255, alpha: 1))
    ctx.fill(titleRect)

    // Subtle divider under title bar
    ctx.setFillColor(CGColor(srgbRed: 56/255, green: 50/255, blue: 82/255, alpha: 0.7))
    ctx.fill(CGRect(x: 0, y: imgH - titleBarH, width: imgW, height: 1))

    // Traffic lights
    let dotY = imgH - titleBarH / 2 - 6
    let dots: [(CGFloat, CGFloat, CGFloat, CGFloat)] = [
        (16, 1.0, 0.37, 0.34),
        (36, 1.0, 0.74, 0.18),
        (56, 0.15, 0.79, 0.25),
    ]
    for (x, r, g, b) in dots {
        ctx.setFillColor(CGColor(srgbRed: r, green: g, blue: b, alpha: 1))
        ctx.fillEllipse(in: CGRect(x: x, y: dotY, width: 12, height: 12))
    }

    // Window title
    let titleText = "nyaaminal — \(frame.width)×\(frame.height)"
    let titleAttr: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 12, weight: .medium),
        .foregroundColor: NSColor(srgbRed: 150/255, green: 144/255, blue: 180/255, alpha: 1),
    ]
    let titleStr = NSAttributedString(string: titleText, attributes: titleAttr)
    let titleSize = titleStr.size()
    titleStr.draw(at: NSPoint(x: (imgW - titleSize.width) / 2, y: imgH - titleBarH / 2 - titleSize.height / 2))

    // Render cells
    for (rowIdx, row) in frame.rows.enumerated() {
        let cellTopY = imgH - titleBarH - CGFloat(rowIdx) * cellH
        let cellY = cellTopY - cellH

        for (colIdx, cell) in row.enumerated() {
            let cellX = padX + CGFloat(colIdx) * cellW
            let cellRect = CGRect(x: cellX, y: cellY, width: cellW + 0.35, height: cellH + 0.35)

            // Background
            if cell.bg != bgRgb {
                ctx.setFillColor(cgColor(cell.bg))
                ctx.fill(cellRect)
            }

            let sym = cell.s
            if sym == " " || sym.isEmpty { continue }

            let fg = cgColor(cell.fg)
            switch sym {
            case "█":
                ctx.setFillColor(fg)
                ctx.fill(CGRect(x: cellX, y: cellY, width: cellW + 0.35, height: cellH + 0.35))
            case "▀":
                ctx.setFillColor(fg)
                ctx.fill(CGRect(x: cellX, y: cellY + cellH / 2, width: cellW + 0.35, height: cellH / 2 + 0.35))
            case "▄":
                ctx.setFillColor(fg)
                ctx.fill(CGRect(x: cellX, y: cellY, width: cellW + 0.35, height: cellH / 2 + 0.35))
            case "▁", "▂", "▃", "▅", "▆", "▇":
                let frac: CGFloat = switch sym {
                case "▁": 0.15
                case "▂": 0.28
                case "▃": 0.42
                case "▅": 0.65
                case "▆": 0.78
                default: 0.90
                }
                ctx.setFillColor(fg)
                ctx.fill(CGRect(x: cellX + 1, y: cellY + 2, width: cellW - 2, height: (cellH - 3) * frac))
            default:
                let font = cell.b ? boldFont : regularFont
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: font,
                    .foregroundColor: NSColor(cgColor: fg) ?? NSColor.white,
                ]
                let attrStr = NSAttributedString(string: sym, attributes: attrs)
                attrStr.draw(at: NSPoint(x: cellX, y: cellY + 1.5))
            }
        }
    }

    // Draw crisp Kitty graphics placements centered with aspect ratio preserved
    if let placements = frame.images {
        for p in placements {
            guard let nsImg = NSImage(contentsOfFile: p.path),
                  let cgImg = nsImg.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
                print("WARNING: could not load image \(p.path)")
                continue
            }
            let boxX = padX + CGFloat(p.x) * cellW
            let boxTopY = imgH - titleBarH - CGFloat(p.y) * cellH
            let boxW = CGFloat(p.width) * cellW
            let boxH = CGFloat(p.height) * cellH
            let boxY = boxTopY - boxH

            let imgAspect = CGFloat(cgImg.width) / CGFloat(max(cgImg.height, 1))
            let boxAspect = boxW / max(boxH, 1)
            let drawW: CGFloat
            let drawH: CGFloat
            if imgAspect > boxAspect {
                drawW = boxW
                drawH = boxW / imgAspect
            } else {
                drawH = boxH
                drawW = boxH * imgAspect
            }
            let drawX = boxX + (boxW - drawW) / 2
            let drawY = boxY + (boxH - drawH) / 2
            let targetRect = CGRect(x: drawX, y: drawY, width: drawW, height: drawH)

            ctx.saveGState()
            let imgPath = CGPath(roundedRect: targetRect, cornerWidth: 4, cornerHeight: 4, transform: nil)
            ctx.addPath(imgPath)
            ctx.clip()
            ctx.interpolationQuality = .high
            ctx.draw(cgImg, in: targetRect)
            ctx.restoreGState()
        }
    }

    // Subtle outer border
    ctx.setStrokeColor(CGColor(srgbRed: 72/255, green: 64/255, blue: 105/255, alpha: 0.85))
    ctx.setLineWidth(2.0)
    ctx.addPath(path)
    ctx.strokePath()

    NSGraphicsContext.restoreGraphicsState()

    let outPath = "\(outDir)/\(frame.name).png"
    let pngData = rep.representation(using: .png, properties: [:])!
    try pngData.write(to: URL(fileURLWithPath: outPath))
    print("Wrote \(outPath)")
}
