// The system's types under one name on both platforms: AppKit's on macOS, UIKit's on iOS and iPadOS
// (Mac Catalyst counts as iOS). On macOS they are the same types as before.

#if os(macOS)
import AppKit

public typealias MDView = NSView
public typealias MDColor = NSColor
public typealias MDImage = NSImage
/// Light or dark (`MDCustomBlockProvider.snapshot`).
public typealias MDAppearance = NSAppearance
#else
import UIKit

public typealias MDView = UIView
public typealias MDColor = UIColor
public typealias MDImage = UIImage
/// Light or dark (`MDCustomBlockProvider.snapshot`).
public typealias MDAppearance = UITraitCollection
#endif

/// Runs `draw` with `ctx` as the current context of the system's drawing calls (images, colours,
/// text). The context has y pointing down, as the views' do.
func withPlatformContext(_ ctx: CGContext, _ draw: () -> Void) {
    #if os(macOS)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    draw()
    NSGraphicsContext.restoreGraphicsState()
    #else
    UIGraphicsPushContext(ctx)
    draw()
    UIGraphicsPopContext()
    #endif
}

/// Draws `image` upright into `rect` of a context with y pointing down.
func drawPlatformImage(_ image: MDImage, in rect: CGRect, _ ctx: CGContext) {
    withPlatformContext(ctx) {
        #if os(macOS)
        image.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        #else
        image.draw(in: rect)
        #endif
    }
}
