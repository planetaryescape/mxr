import SwiftUI
import UIKit

public enum MXSwipeTone: String, Sendable, CaseIterable {
    case signal
    case cue
    case danger
    case neutral

    func fill(in theme: MXTheme) -> Color {
        switch self {
        case .signal: theme.signalSoft
        case .cue: theme.tint(theme.cue, percent: 0.18)
        case .danger: theme.tint(theme.danger, percent: 0.18)
        case .neutral: theme.inkOverlay
        }
    }

    func ink(in theme: MXTheme) -> Color {
        switch self {
        case .signal: theme.signal
        case .cue: theme.cue
        case .danger: theme.danger
        case .neutral: theme.text1
        }
    }
}

public struct MXSwipeAction: Identifiable, Sendable {
    public let id: String
    public let title: String
    public let glyph: MXGlyph
    public let tone: MXSwipeTone
    public let opensSheet: Bool
    public let removesRow: Bool
    public let perform: @MainActor @Sendable () -> Void

    public init(
        id: String? = nil,
        title: String,
        glyph: MXGlyph,
        tone: MXSwipeTone,
        opensSheet: Bool = false,
        removesRow: Bool = true,
        perform: @escaping @MainActor @Sendable () -> Void
    ) {
        self.id = id ?? title
        self.title = title
        self.glyph = glyph
        self.tone = tone
        self.opensSheet = opensSheet
        self.removesRow = removesRow
        self.perform = perform
    }

    var slidesOut: Bool { removesRow && !opensSheet }
}

public struct MXSwipeEdge: Sendable {
    public let short: MXSwipeAction
    public let long: MXSwipeAction?

    public init(short: MXSwipeAction, long: MXSwipeAction? = nil) {
        self.short = short
        self.long = long
    }

    var actions: [MXSwipeAction] { [short] + (long.map { [$0] } ?? []) }
}

@MainActor
@Observable
public final class MXSwipeCoordinator {
    public private(set) var activeRowID: AnyHashable?

    public init() {}

    public func begin(_ id: AnyHashable) {
        activeRowID = id
    }

    public func end(_ id: AnyHashable) {
        if activeRowID == id { activeRowID = nil }
    }

    public func settleAll() {
        activeRowID = nil
    }
}

public enum MXSwipeMetrics {
    public static let edgeIgnore: CGFloat = 24
    public static let axisLockDistance: CGFloat = 10
    public static let axisLockRatio: CGFloat = 1.5
    public static let stage1: CGFloat = 72
    public static let stage2Fraction: CGFloat = 0.55
    public static let flickVelocity: CGFloat = 900
    public static let flickMinimum: CGFloat = 40
}

public struct MXSwipeRow<Content: View>: View {
    private enum Stage: Int {
        case none
        case one
        case two
    }

    private let id: AnyHashable
    private let leading: MXSwipeEdge?
    private let trailing: MXSwipeEdge?
    private let content: Content

    @Environment(\.mxTheme) private var theme
    @Environment(\.mxReducesMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var layoutDirection
    @Environment(MXSwipeCoordinator.self) private var coordinator: MXSwipeCoordinator?

    @State private var offset: CGFloat = 0
    @State private var stage: Stage = .none
    @State private var rowWidth: CGFloat = 0
    @State private var isTracking = false
    @State private var isCommitting = false
    @State private var collapse: CGFloat = 0
    @State private var fade: Double = 1

    public init(
        id: some Hashable,
        leading: MXSwipeEdge? = nil,
        trailing: MXSwipeEdge? = nil,
        @ViewBuilder content: () -> Content
    ) {
        self.id = AnyHashable(id)
        self.leading = leading
        self.trailing = trailing
        self.content = content()
    }

    public var body: some View {
        MXCollapseLayout(progress: collapse) {
            ZStack {
                underlay
                content
                    .background(theme.inkDesk)
                    .offset(x: offset)
                    .opacity(fade)
            }
            .clipped()
        }
        .onGeometryChange(for: CGFloat.self) { proxy in
            proxy.size.width
        } action: { width in
            rowWidth = width
        }
        .gesture(
            MXSwipePanGesture(
                isEnabled: !isCommitting && (leading != nil || trailing != nil),
                isRightToLeft: layoutDirection == .rightToLeft,
                allowsLeading: leading != nil,
                allowsTrailing: trailing != nil,
                onBegan: began,
                onChanged: changed,
                onEnded: ended,
                onCancelled: cancelled
            )
        )
        .accessibilityElement(children: .combine)
        .accessibilityActions {
            ForEach(allActions) { action in
                Button(action.title) {
                    action.perform()
                }
            }
        }
        .onChange(of: coordinator?.activeRowID) { _, active in
            guard let active, active != id, offset != 0, !isCommitting, !isTracking else { return }
            settleBack()
        }
    }

    private var allActions: [MXSwipeAction] {
        (leading?.actions ?? []) + (trailing?.actions ?? [])
    }

    private var stage2Distance: CGFloat {
        max(rowWidth * MXSwipeMetrics.stage2Fraction, MXSwipeMetrics.stage1 + 24)
    }

    private var activeEdge: MXSwipeEdge? {
        offset > 0 ? leading : (offset < 0 ? trailing : nil)
    }

    private var displayedAction: MXSwipeAction? {
        guard let edge = activeEdge else { return nil }
        if stage == .two, let long = edge.long { return long }
        return edge.short
    }

    @ViewBuilder
    private var underlay: some View {
        if let action = displayedAction {
            let revealed = abs(offset)
            let progress = min(revealed / MXSwipeMetrics.stage1, 1)
            ZStack(alignment: offset > 0 ? .leading : .trailing) {
                action.tone.fill(in: theme)
                HStack(spacing: MXSpace.s) {
                    MXIcon(action.glyph, size: .row)
                        .scaleEffect(stage == .two ? 1.08 : 1)
                    Text(action.title)
                        .mxFont(.control)
                        .lineLimit(1)
                }
                .foregroundStyle(action.tone.ink(in: theme))
                .opacity(progress)
                .padding(.horizontal, MXSpace.l)
                .frame(width: max(revealed, 0), alignment: offset > 0 ? .trailing : .leading)
                .clipped()
            }
            .id(action.id)
            .transition(.opacity)
            .animation(MXMotion.easeOut(duration: MXMotion.fast), value: stage)
            .accessibilityHidden(true)
        }
    }

    private func layoutTravel(_ screenTranslation: CGFloat) -> CGFloat {
        layoutDirection == .rightToLeft ? -screenTranslation : screenTranslation
    }

    private func began() {
        isTracking = true
        coordinator?.begin(id)
        MXHaptics.shared.prepareSwipe()
    }

    private func changed(_ screenTranslation: CGFloat) {
        let travel = layoutTravel(screenTranslation)
        let edge = travel > 0 ? leading : (travel < 0 ? trailing : nil)
        guard let edge else {
            offset = 0
            updateStage(.none)
            return
        }
        offset = travel
        let distance = abs(travel)
        let next: Stage
        if edge.long != nil && distance >= stage2Distance {
            next = .two
        } else if distance >= MXSwipeMetrics.stage1 {
            next = .one
        } else {
            next = .none
        }
        updateStage(next)
    }

    private func updateStage(_ next: Stage) {
        guard next != stage else { return }
        if next.rawValue > stage.rawValue {
            if next == .two { MXHaptics.shared.swipeStage2() } else { MXHaptics.shared.swipeStage1() }
        } else {
            MXHaptics.shared.swipeFallback()
        }
        stage = next
    }

    private func ended(_ screenTranslation: CGFloat, _ screenVelocity: CGFloat) {
        isTracking = false
        let travel = layoutTravel(screenTranslation)
        let velocity = layoutTravel(screenVelocity)
        let edge = travel > 0 ? leading : (travel < 0 ? trailing : nil)
        let direction: CGFloat = travel >= 0 ? 1 : -1
        let reversing = velocity * direction < -MXSwipeMetrics.flickVelocity
        guard let edge, !reversing else {
            settleBack()
            return
        }
        let flicked = abs(travel) >= MXSwipeMetrics.flickMinimum && velocity * direction > MXSwipeMetrics.flickVelocity
        switch stage {
        case .two:
            commit(edge.long ?? edge.short, direction: direction)
        case .one:
            commit(edge.short, direction: direction)
        case .none where flicked:
            commit(edge.short, direction: direction)
        case .none:
            settleBack()
        }
    }

    private func cancelled() {
        isTracking = false
        settleBack()
    }

    private func settleBack() {
        withAnimation(MXMotion.spring(duration: MXMotion.slow)) {
            offset = 0
        } completion: {
            stage = .none
            coordinator?.end(id)
        }
    }

    private func commit(_ action: MXSwipeAction, direction: CGFloat) {
        guard action.slidesOut else {
            withAnimation(MXMotion.spring(duration: MXMotion.slow)) {
                offset = 0
            } completion: {
                stage = .none
                coordinator?.end(id)
            }
            action.perform()
            return
        }
        isCommitting = true
        if reduceMotion {
            withAnimation(.linear(duration: MXMotion.fast)) {
                fade = 0
            } completion: {
                var transaction = Transaction()
                transaction.disablesAnimations = true
                withTransaction(transaction) {
                    collapse = 1
                    action.perform()
                }
                scheduleRestore()
            }
            return
        }
        let target = direction * (max(rowWidth, 320) + 48)
        withAnimation(MXMotion.easeOut(duration: MXMotion.slow)) {
            offset = target
        } completion: {
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                collapse = 1
                action.perform()
            }
            scheduleRestore()
        }
    }

    private func scheduleRestore() {
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(MXMotion.land))
            withAnimation(MXMotion.easeOut(duration: MXMotion.fast)) {
                collapse = 0
                offset = 0
                fade = 1
            }
            stage = .none
            isCommitting = false
            coordinator?.end(id)
        }
    }
}

struct MXCollapseLayout: Layout {
    var progress: CGFloat

    var animatableData: CGFloat {
        get { progress }
        set { progress = newValue }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize {
        guard let subview = subviews.first else { return .zero }
        let size = subview.sizeThatFits(proposal)
        return CGSize(width: size.width, height: size.height * (1 - min(max(progress, 0), 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        guard let subview = subviews.first else { return }
        let size = subview.sizeThatFits(ProposedViewSize(width: bounds.width, height: proposal.height))
        subview.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: size.height))
    }
}

struct MXSwipePanGesture: UIGestureRecognizerRepresentable {
    let isEnabled: Bool
    let isRightToLeft: Bool
    let allowsLeading: Bool
    let allowsTrailing: Bool
    let onBegan: () -> Void
    let onChanged: (CGFloat) -> Void
    let onEnded: (CGFloat, CGFloat) -> Void
    let onCancelled: () -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> MXSwipePanDelegate {
        MXSwipePanDelegate()
    }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let recognizer = UIPanGestureRecognizer()
        recognizer.maximumNumberOfTouches = 1
        recognizer.delegate = context.coordinator
        context.coordinator.isRightToLeft = isRightToLeft
        context.coordinator.allowsLeading = allowsLeading
        context.coordinator.allowsTrailing = allowsTrailing
        recognizer.isEnabled = isEnabled
        return recognizer
    }

    func updateUIGestureRecognizer(_ recognizer: UIPanGestureRecognizer, context: Context) {
        context.coordinator.isRightToLeft = isRightToLeft
        context.coordinator.allowsLeading = allowsLeading
        context.coordinator.allowsTrailing = allowsTrailing
        recognizer.isEnabled = isEnabled
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) {
        let window = recognizer.view?.window
        let translation = recognizer.translation(in: window).x
        switch recognizer.state {
        case .began:
            onBegan()
            onChanged(translation)
        case .changed:
            onChanged(translation)
        case .ended:
            onEnded(translation, recognizer.velocity(in: window).x)
        case .cancelled, .failed:
            onCancelled()
        default:
            break
        }
    }
}

@MainActor
final class MXSwipePanDelegate: NSObject, UIGestureRecognizerDelegate {
    var isRightToLeft = false
    var allowsLeading = true
    var allowsTrailing = true

    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        guard let pan = gestureRecognizer as? UIPanGestureRecognizer, let window = pan.view?.window else { return false }
        let translation = pan.translation(in: window)
        let location = pan.location(in: window)
        let startX = location.x - translation.x
        let fromLeadingEdge = isRightToLeft ? window.bounds.width - startX : startX
        if fromLeadingEdge < MXSwipeMetrics.edgeIgnore { return false }
        var horizontal = abs(translation.x)
        var vertical = abs(translation.y)
        var signedX = translation.x
        if hypot(horizontal, vertical) < 1 {
            let velocity = pan.velocity(in: window)
            horizontal = abs(velocity.x)
            vertical = abs(velocity.y)
            signedX = velocity.x
        }
        guard horizontal >= vertical * MXSwipeMetrics.axisLockRatio else { return false }
        let travel = isRightToLeft ? -signedX : signedX
        if travel > 0 && !allowsLeading { return false }
        if travel < 0 && !allowsTrailing { return false }
        return true
    }

    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        otherGestureRecognizer is UIPanGestureRecognizer
            && !(otherGestureRecognizer is UIScreenEdgePanGestureRecognizer)
            && otherGestureRecognizer.view is UIScrollView
    }

    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRequireFailureOf otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        otherGestureRecognizer is UIScreenEdgePanGestureRecognizer
    }
}

public struct MXSwipeActionButtons: View {
    private let actions: [MXSwipeAction]

    public init(_ actions: [MXSwipeAction]) {
        self.actions = actions
    }

    public init(leading: MXSwipeEdge?, trailing: MXSwipeEdge?) {
        self.actions = (leading?.actions ?? []) + (trailing?.actions ?? [])
    }

    public var body: some View {
        ForEach(actions) { action in
            Button(role: action.tone == .danger ? .destructive : nil) {
                action.perform()
            } label: {
                Label(action.title, systemImage: action.glyph.systemName)
            }
        }
    }
}
