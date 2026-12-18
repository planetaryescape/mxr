import SwiftUI
import UIKit

public final class MXTwoFingerPanDelegate: NSObject, UIGestureRecognizerDelegate {
    public func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        true
    }
}

public struct MXTwoFingerSelectGesture: UIGestureRecognizerRepresentable {
    let isEnabled: Bool
    let onBegan: (CGPoint) -> Void
    let onChanged: (CGPoint) -> Void
    let onEnded: () -> Void

    public init(
        isEnabled: Bool,
        onBegan: @escaping (CGPoint) -> Void,
        onChanged: @escaping (CGPoint) -> Void,
        onEnded: @escaping () -> Void
    ) {
        self.isEnabled = isEnabled
        self.onBegan = onBegan
        self.onChanged = onChanged
        self.onEnded = onEnded
    }

    public func makeCoordinator(converter: CoordinateSpaceConverter) -> MXTwoFingerPanDelegate {
        MXTwoFingerPanDelegate()
    }

    public func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let recognizer = UIPanGestureRecognizer()
        recognizer.minimumNumberOfTouches = 2
        recognizer.maximumNumberOfTouches = 2
        recognizer.delegate = context.coordinator
        recognizer.isEnabled = isEnabled
        return recognizer
    }

    public func updateUIGestureRecognizer(_ recognizer: UIPanGestureRecognizer, context: Context) {
        recognizer.isEnabled = isEnabled
    }

    public func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) {
        let location = context.converter.localLocation
        switch recognizer.state {
        case .began:
            onBegan(location)
        case .changed:
            onChanged(location)
        case .ended, .cancelled, .failed:
            onEnded()
        default:
            break
        }
    }
}

public struct MXRangeSelection: Equatable, Sendable {
    public let anchor: Int
    public let base: Set<String>

    public init(anchor: Int, base: Set<String>) {
        self.anchor = anchor
        self.base = base
    }

    public func selection(to index: Int, ids: [String]) -> Set<String> {
        guard ids.indices.contains(anchor), ids.indices.contains(index) else { return base }
        let range = min(anchor, index)...max(anchor, index)
        return base.union(ids[range])
    }

    public static func index(at y: CGFloat, ids: [String], frames: [String: CGRect]) -> Int? {
        ids.firstIndex { id in
            guard let frame = frames[id] else { return false }
            return y >= frame.minY && y < frame.maxY
        }
    }
}
