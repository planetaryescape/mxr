import SwiftUI

struct AskTranscriptBlock: Identifiable {
    enum Kind {
        case user(String)
        case answer(MxrAskItem)
        case summary(MxrAskItem)
        case steps([MxrAskItem])
    }

    let id: String
    let kind: Kind
}

enum AskTranscript {
    static func blocks(for conversation: MxrAskConversation) -> [AskTranscriptBlock] {
        var blocks: [AskTranscriptBlock] = []
        var steps: [MxrAskItem] = []

        func flushSteps() {
            guard let first = steps.first else { return }
            blocks.append(AskTranscriptBlock(id: "steps-\(first.id)", kind: .steps(steps)))
            steps = []
        }

        for item in conversation.items {
            switch item.kind {
            case "user":
                flushSteps()
                blocks.append(AskTranscriptBlock(id: item.id, kind: .user(item.text)))
            case "assistant":
                flushSteps()
                blocks.append(AskTranscriptBlock(id: item.id, kind: .answer(item)))
            case "summary":
                flushSteps()
                blocks.append(AskTranscriptBlock(id: item.id, kind: .summary(item)))
            case "tool_call":
                if item.tool == "ask_user", item.state == "answered" {
                    flushSteps()
                    let text = MxrAskText.answeredWith(item.result) ?? item.stepTitle
                    blocks.append(AskTranscriptBlock(id: item.id, kind: .user(text)))
                } else {
                    steps.append(item)
                }
            default:
                continue
            }
        }
        flushSteps()
        return blocks
    }

    static func foldLine(_ items: [MxrAskItem]) -> String {
        var found: UInt64?
        for item in items where item.state != "failed" {
            if let total = item.readout?.total { found = max(found ?? 0, total) }
        }
        let changed = items.filter { $0.state == "approved" || $0.state == "auto_approved" }.count
        let waiting = items.filter { $0.state == "waiting" }.count
        let failed = items.filter { $0.state == "failed" }.count
        var parts = [items.count == 1 ? "1 step" : "\(items.count) steps"]
        if let found { parts.append("\(found) found") }
        if changed > 0 { parts.append(changed == 1 ? "1 change made" : "\(changed) changes made") }
        if waiting > 0 { parts.append(waiting == 1 ? "1 change waiting" : "\(waiting) changes waiting") }
        if failed > 0 { parts.append("\(failed) failed") }
        return parts.joined(separator: " · ")
    }

    static func stateWords(_ state: String?) -> String {
        switch state {
        case "running": "Running"
        case "done": "Done"
        case "failed": "Failed"
        case "waiting": "Waiting for you"
        case "approved": "Approved"
        case "auto_approved": "Ran without asking"
        case "declined": "Sent back"
        case "answered": "Answered"
        case "cancelled": "Stopped"
        case "interrupted": "Interrupted"
        default: "Done"
        }
    }

    static func stateGlyph(_ state: String?) -> (glyph: MXGlyph, tone: MXTone) {
        switch state {
        case "failed": (.warning, .danger)
        case "waiting": (.snooze, .cue)
        case "declined", "cancelled", "interrupted": (.close, .faint)
        default: (.check, .ok)
        }
    }
}
