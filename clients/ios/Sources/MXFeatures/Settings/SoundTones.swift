import AVFoundation
import Foundation

struct MxrTonePartial: Sendable, Equatable {
    enum Wave: Sendable, Equatable {
        case sine
        case triangle
    }

    let wave: Wave
    let from: Double
    let to: Double?
    let at: Double
    let length: Double
    let level: Double

    init(_ wave: Wave, from: Double, to: Double? = nil, at: Double = 0, length: Double, level: Double) {
        self.wave = wave
        self.from = from
        self.to = to
        self.at = at
        self.length = length
        self.level = level
    }
}

enum MxrTone {
    static let masterLevel = 0.2
    static let attackSeconds = 0.012
    static let silent = 0.0001
    static let tailSeconds = 0.02
    static let allDone = "low_tide"

    static let voices: [String: [MxrTonePartial]] = [
        "sent": [
            MxrTonePartial(.sine, from: 523, to: 784, length: 0.16, level: 1),
            MxrTonePartial(.sine, from: 1046, to: 1568, length: 0.12, level: 0.18)
        ],
        "archive": [MxrTonePartial(.triangle, from: 392, to: 294, length: 0.14, level: 0.9)],
        "pop": [MxrTonePartial(.sine, from: 660, to: 440, length: 0.09, level: 0.8)],
        "glass": [
            MxrTonePartial(.sine, from: 1318, length: 0.22, level: 0.55),
            MxrTonePartial(.sine, from: 1976, length: 0.16, level: 0.2)
        ],
        "bell": [
            MxrTonePartial(.sine, from: 880, length: 0.24, level: 0.7),
            MxrTonePartial(.sine, from: 1760, length: 0.14, level: 0.15)
        ],
        "thud": [MxrTonePartial(.sine, from: 150, to: 95, length: 0.16, level: 1)],
        "alert": [
            MxrTonePartial(.triangle, from: 587, length: 0.1, level: 0.7),
            MxrTonePartial(.triangle, from: 440, at: 0.1, length: 0.12, level: 0.7)
        ],
        "low_tide": [
            MxrTonePartial(.sine, from: 392, length: 0.15, level: 0.8),
            MxrTonePartial(.sine, from: 587, at: 0.09, length: 0.16, level: 0.8)
        ]
    ]

    static func clampVolume(_ volume: Double) -> Double {
        volume.isFinite ? min(1, max(0, volume)) : 0
    }

    static func samples(for voice: String, volume: Double, sampleRate: Double) -> [Float] {
        guard let partials = voices[voice], sampleRate > 0 else { return [] }
        let gain = clampVolume(volume) * masterLevel
        let audible = partials.filter { $0.level * gain > silent }
        guard !audible.isEmpty else { return [] }
        let duration = audible.map { $0.at + $0.length }.max() ?? 0
        let frameCount = Int(((duration + tailSeconds) * sampleRate).rounded(.up))
        var output = [Float](repeating: 0, count: frameCount)
        for partial in audible {
            render(partial, peak: partial.level * gain, sampleRate: sampleRate, into: &output)
        }
        return output
    }

    private static func render(_ partial: MxrTonePartial, peak: Double, sampleRate: Double, into output: inout [Float]) {
        let startFrame = Int((partial.at * sampleRate).rounded())
        let frames = Int((partial.length * sampleRate).rounded())
        guard frames > 0 else { return }
        let attack = min(attackSeconds, partial.length)
        var phase = 0.0
        for frame in 0..<frames {
            let index = startFrame + frame
            guard index < output.count else { break }
            let t = Double(frame) / sampleRate
            let frequency = partial.to.map { partial.from * pow($0 / partial.from, t / partial.length) } ?? partial.from
            let level: Double
            if t < attack {
                level = silent * pow(peak / silent, t / attack)
            } else {
                let decay = partial.length - attack
                let progress = decay > 0 ? (t - attack) / decay : 1
                level = peak * pow(silent / peak, progress)
            }
            output[index] += Float(level * wave(partial.wave, phase: phase))
            phase += frequency / sampleRate
            phase -= phase.rounded(.down)
        }
    }

    private static func wave(_ wave: MxrTonePartial.Wave, phase: Double) -> Double {
        switch wave {
        case .sine:
            sin(2 * Double.pi * phase)
        case .triangle:
            phase < 0.25 ? 4 * phase : (phase < 0.75 ? 2 - 4 * phase : 4 * phase - 4)
        }
    }
}

@MainActor
final class MxrTonePlayer {
    enum Failure: Error {
        case noSound
        case audio(Error)
    }

    static let shared = MxrTonePlayer()

    private let engine = AVAudioEngine()
    private let node = AVAudioPlayerNode()
    private var isWired = false
    private var wiredFormat: AVAudioFormat?

    private init() {}

    func play(_ voice: String, volume: Double) throws(Failure) {
        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(.ambient, mode: .default)
            try session.setActive(true)
        } catch {
            throw .audio(error)
        }
        let sampleRate = session.sampleRate > 0 ? session.sampleRate : 44_100
        let samples = MxrTone.samples(for: voice, volume: volume, sampleRate: sampleRate)
        guard !samples.isEmpty,
              let format = AVAudioFormat(standardFormatWithSampleRate: sampleRate, channels: 1),
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count)),
              let channel = buffer.floatChannelData?[0] else {
            throw .noSound
        }
        buffer.frameLength = AVAudioFrameCount(samples.count)
        samples.withUnsafeBufferPointer { source in
            guard let base = source.baseAddress else { return }
            channel.update(from: base, count: samples.count)
        }
        do {
            if !isWired {
                engine.attach(node)
                isWired = true
            }
            if wiredFormat != format {
                if engine.isRunning { engine.stop() }
                engine.disconnectNodeOutput(node)
                engine.connect(node, to: engine.mainMixerNode, format: format)
                wiredFormat = format
            }
            if !engine.isRunning {
                engine.prepare()
                try engine.start()
            }
        } catch {
            throw .audio(error)
        }
        node.stop()
        node.scheduleBuffer(buffer, at: nil, options: .interrupts)
        node.play()
    }
}
