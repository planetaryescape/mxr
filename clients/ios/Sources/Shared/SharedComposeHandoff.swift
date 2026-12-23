import Foundation
import UniformTypeIdentifiers

public struct InitialComposeAttachment: Identifiable, Hashable, Sendable {
    public let id: UUID
    public let name: String
    public let mimeType: String
    public let data: Data

    public init(id: UUID = UUID(), name: String, mimeType: String, data: Data) {
        self.id = id
        self.name = name
        self.mimeType = mimeType
        self.data = data
    }
}

public enum MXSharedCompose {
    public static let appGroupID = "group.xyz.planetaryescape.Mxr"
    public static let maxAttachmentBytes = 25 * 1024 * 1024
    private static let sharesFolderName = "PendingShares"
    private static let manifestName = "payload.json"

    public struct StagedAttachment: Codable, Hashable, Sendable {
        public let filename: String
        public let mimeType: String
        public let relativePath: String
        public let sizeBytes: Int

        public init(filename: String, mimeType: String, relativePath: String, sizeBytes: Int) {
            self.filename = filename
            self.mimeType = mimeType
            self.relativePath = relativePath
            self.sizeBytes = sizeBytes
        }
    }

    public struct Payload: Codable, Hashable, Sendable {
        public let id: String
        public let subject: String?
        public let body: String?
        public let attachments: [StagedAttachment]
        public let warnings: [String]
        public let createdAt: Date

        public init(
            id: String,
            subject: String?,
            body: String?,
            attachments: [StagedAttachment],
            warnings: [String] = [],
            createdAt: Date = Date()
        ) {
            self.id = id
            self.subject = subject
            self.body = body
            self.attachments = attachments
            self.warnings = warnings
            self.createdAt = createdAt
        }
    }

    public struct LoadedPayload: Sendable {
        public let id: String
        public let subject: String?
        public let body: String?
        public let attachments: [InitialComposeAttachment]
        public let warnings: [String]
    }

    public struct InputFile: Sendable {
        public let filename: String
        public let mimeType: String
        public let data: Data

        public init(filename: String, mimeType: String, data: Data) {
            self.filename = filename
            self.mimeType = mimeType
            self.data = data
        }
    }

    public static func containerURL(baseOverride: URL? = nil) -> URL? {
        if let baseOverride { return baseOverride }
        return FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroupID)
    }

    public static func sharesDirectory(baseOverride: URL? = nil) -> URL? {
        containerURL(baseOverride: baseOverride)?.appendingPathComponent(sharesFolderName, isDirectory: true)
    }

    public static func sanitizeFilename(_ raw: String, fallbackExtension: String? = nil) -> String {
        let base = (raw as NSString).lastPathComponent
        let cleaned = base.replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if cleaned.isEmpty || cleaned == "." || cleaned == ".." {
            if let ext = fallbackExtension, !ext.isEmpty {
                return "attachment.\(ext)"
            }
            return "attachment"
        }
        return cleaned
    }

    public static func mimeType(forFilename name: String, contentType: UTType? = nil) -> String {
        if let mime = contentType?.preferredMIMEType, !mime.isEmpty {
            return mime
        }
        let ext = (name as NSString).pathExtension
        if !ext.isEmpty, let type = UTType(filenameExtension: ext), let mime = type.preferredMIMEType {
            return mime
        }
        return "application/octet-stream"
    }

    public static func stage(
        subject: String?,
        body: String?,
        files: [InputFile],
        warnings: [String] = [],
        baseOverride: URL? = nil
    ) throws -> Payload {
        guard let root = sharesDirectory(baseOverride: baseOverride) else {
            throw CocoaError(.fileNoSuchFile)
        }
        let id = UUID().uuidString.lowercased()
        let dir = root.appendingPathComponent(id, isDirectory: true)
        let fm = FileManager.default
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)

        var staged: [StagedAttachment] = []
        var allWarnings = warnings
        var usedNames: Set<String> = []

        for (index, file) in files.enumerated() {
            let safe = sanitizeFilename(file.filename)
            if file.data.isEmpty {
                allWarnings.append("\(safe) is empty and was skipped.")
                continue
            }
            if file.data.count > maxAttachmentBytes {
                allWarnings.append("\(safe) is larger than 25 MB and was skipped.")
                continue
            }
            var storedName = "\(index + 1)-\(safe)"
            while usedNames.contains(storedName) {
                storedName = "\(UUID().uuidString.prefix(6))-\(safe)"
            }
            usedNames.insert(storedName)
            let dest = dir.appendingPathComponent(storedName)
            try file.data.write(to: dest, options: .atomic)
            staged.append(
                StagedAttachment(
                    filename: safe,
                    mimeType: file.mimeType.isEmpty ? "application/octet-stream" : file.mimeType,
                    relativePath: storedName,
                    sizeBytes: file.data.count
                )
            )
        }

        let payload = Payload(
            id: id,
            subject: subject?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == true ? nil : subject,
            body: body?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == true ? nil : body,
            attachments: staged,
            warnings: allWarnings
        )
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let manifestData = try encoder.encode(payload)
        try manifestData.write(to: dir.appendingPathComponent(manifestName), options: .atomic)
        pruneStale(baseOverride: baseOverride)
        return payload
    }

    public static func load(id: String, baseOverride: URL? = nil) -> LoadedPayload? {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !trimmed.contains("/"),
              !trimmed.contains(".."),
              let root = sharesDirectory(baseOverride: baseOverride) else {
            return nil
        }
        let dir = root.appendingPathComponent(trimmed, isDirectory: true)
        let manifestURL = dir.appendingPathComponent(manifestName)
        guard let manifestData = try? Data(contentsOf: manifestURL) else {
            return nil
        }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        guard let payload = try? decoder.decode(Payload.self, from: manifestData) else {
            return nil
        }
        var loadedFiles: [InitialComposeAttachment] = []
        var warnings = payload.warnings
        for entry in payload.attachments {
            let fileURL = dir.appendingPathComponent(entry.relativePath)
            if let data = try? Data(contentsOf: fileURL), !data.isEmpty {
                loadedFiles.append(
                    InitialComposeAttachment(
                        name: entry.filename,
                        mimeType: entry.mimeType,
                        data: data
                    )
                )
            } else {
                warnings.append("Could not read \(entry.filename).")
            }
        }
        return LoadedPayload(
            id: payload.id,
            subject: payload.subject,
            body: payload.body,
            attachments: loadedFiles,
            warnings: warnings
        )
    }

    public static func cleanup(id: String, baseOverride: URL? = nil) {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !trimmed.contains("/"),
              !trimmed.contains(".."),
              let root = sharesDirectory(baseOverride: baseOverride) else {
            return
        }
        let dir = root.appendingPathComponent(trimmed, isDirectory: true)
        try? FileManager.default.removeItem(at: dir)
    }

    public static func pruneStale(olderThan maxAge: TimeInterval = 24 * 3600, baseOverride: URL? = nil) {
        guard let root = sharesDirectory(baseOverride: baseOverride) else { return }
        let fm = FileManager.default
        guard let items = try? fm.contentsOfDirectory(
            at: root,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ) else { return }
        let cutoff = Date().addingTimeInterval(-maxAge)
        for item in items {
            let values = try? item.resourceValues(forKeys: [.contentModificationDateKey])
            if let modified = values?.contentModificationDate, modified < cutoff {
                try? fm.removeItem(at: item)
            }
        }
    }
}
