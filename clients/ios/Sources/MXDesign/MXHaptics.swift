import CoreHaptics
import Foundation
import os
import UIKit

@MainActor
public final class MXHaptics {
    public static let shared = MXHaptics()
    public static let enabledDefaultsKey = "mx.feedback.haptics"

    private let defaults: UserDefaults
    private let logger = Logger(subsystem: "mxr.design", category: "haptics")
    private let selection = UISelectionFeedbackGenerator()
    private let soft = UIImpactFeedbackGenerator(style: .soft)
    private let medium = UIImpactFeedbackGenerator(style: .medium)
    private let rigid = UIImpactFeedbackGenerator(style: .rigid)
    private let notification = UINotificationFeedbackGenerator()
    private let supportsCoreHaptics: Bool
    private var engine: CHHapticEngine?
    private var tidePattern: CHHapticPattern?

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        supportsCoreHaptics = CHHapticEngine.capabilitiesForHardware().supportsHaptics
    }

    public var isEnabled: Bool {
        get { defaults.object(forKey: Self.enabledDefaultsKey) as? Bool ?? true }
        set { defaults.set(newValue, forKey: Self.enabledDefaultsKey) }
    }

    public func prepareSwipe() {
        guard isEnabled else { return }
        selection.prepare()
        medium.prepare()
    }

    public func prepareTick() {
        guard isEnabled else { return }
        soft.prepare()
    }

    public func swipeStage1() {
        guard isEnabled else { return }
        selection.selectionChanged()
        selection.prepare()
    }

    public func swipeStage2() {
        guard isEnabled else { return }
        medium.impactOccurred(intensity: 0.7)
        medium.prepare()
    }

    public func swipeFallback() {
        guard isEnabled else { return }
        selection.selectionChanged()
        selection.prepare()
    }

    public func rowSelected() {
        guard isEnabled else { return }
        selection.selectionChanged()
        selection.prepare()
    }

    public func todoTick() {
        guard isEnabled else { return }
        soft.impactOccurred(intensity: 0.5)
    }

    public func undo() {
        guard isEnabled else { return }
        rigid.impactOccurred(intensity: 0.4)
    }

    public func sendPressed() {
        guard isEnabled else { return }
        medium.impactOccurred(intensity: 0.6)
    }

    public func codeCopied() {
        guard isEnabled else { return }
        notification.notificationOccurred(.success)
    }

    public func pairingApproved() {
        guard isEnabled else { return }
        notification.notificationOccurred(.success)
    }

    public func screeningChoice() {
        guard isEnabled else { return }
        selection.selectionChanged()
    }

    public func failure() {
        guard isEnabled else { return }
        notification.notificationOccurred(.error)
    }

    public func lowTide() {
        guard isEnabled, supportsCoreHaptics else { return }
        do {
            let engine = try runningEngine()
            let pattern = try loadTidePattern()
            let player = try engine.makePlayer(with: pattern)
            try player.start(atTime: CHHapticTimeImmediate)
        } catch {
            logger.error("Low tide haptic failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    private func runningEngine() throws -> CHHapticEngine {
        if let engine {
            try engine.start()
            return engine
        }
        let engine = try CHHapticEngine()
        engine.playsHapticsOnly = true
        engine.isAutoShutdownEnabled = true
        engine.resetHandler = Self.makeResetHandler(for: self)
        try engine.start()
        self.engine = engine
        return engine
    }

    nonisolated static func makeResetHandler(for haptics: MXHaptics) -> @Sendable () -> Void {
        { [weak haptics] in
            Task { @MainActor in
                haptics?.clearEngine()
            }
        }
    }

    private func clearEngine() {
        engine = nil
    }

    private func loadTidePattern() throws -> CHHapticPattern {
        if let tidePattern { return tidePattern }
        let url = Bundle.main.url(forResource: "tide", withExtension: "ahap", subdirectory: "Haptics")
            ?? Bundle.main.url(forResource: "tide", withExtension: "ahap")
        let pattern: CHHapticPattern
        if let url {
            do {
                pattern = try CHHapticPattern(contentsOf: url)
            } catch {
                logger.error("tide.ahap did not load: \(error.localizedDescription, privacy: .public)")
                pattern = try Self.fallbackTidePattern()
            }
        } else {
            pattern = try Self.fallbackTidePattern()
        }
        tidePattern = pattern
        return pattern
    }

    static func fallbackTidePattern() throws -> CHHapticPattern {
        let drawBack = CHHapticEvent(
            eventType: .hapticContinuous,
            parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: 0.18),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.05),
                CHHapticEventParameter(parameterID: .attackTime, value: 0),
                CHHapticEventParameter(parameterID: .decayTime, value: 1.1),
                CHHapticEventParameter(parameterID: .sustained, value: 0),
            ],
            relativeTime: 0,
            duration: 1.1
        )
        let glint = CHHapticEvent(
            eventType: .hapticTransient,
            parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: 0.3),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.4),
            ],
            relativeTime: 0.72
        )
        return try CHHapticPattern(events: [drawBack, glint], parameters: [])
    }
}
