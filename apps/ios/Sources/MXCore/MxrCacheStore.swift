import Foundation
import SQLite3

public struct PendingActionRecord: Codable, Sendable, Identifiable {
    public let id: String
    public let namespace: String
    public let kind: String
    public let payloadJSON: String
    public let createdAt: Date
    public let attempts: Int

    public init(
        id: String = UUID().uuidString,
        namespace: String,
        kind: String,
        payloadJSON: String,
        createdAt: Date = .now,
        attempts: Int = 0
    ) {
        self.id = id
        self.namespace = namespace
        self.kind = kind
        self.payloadJSON = payloadJSON
        self.createdAt = createdAt
        self.attempts = attempts
    }
}

public struct CachedSearchRow: Sendable, Identifiable {
    public let id: String
    public let threadID: String
    public let accountID: String
    public let sender: String
    public let subject: String
    public let snippet: String
    public let date: Date
    public let unread: Bool
}

public struct DraftReplyRecipients: Codable, Sendable, Equatable {
    public let to: [String]
    public let cc: [String]
}

public struct LocalDraftRecord: Codable, Sendable, Identifiable {
    public let id: String
    public let namespace: String
    public let accountID: String
    public let threadID: String?
    public let replyToMessageID: String?
    public let kind: String?
    public let suggestedRecipients: DraftReplyRecipients?
    public let to: [String]
    public let cc: [String]
    public let bcc: [String]
    public let subject: String
    public let bodyMarkdown: String
    public let attachmentPaths: [String]?
    public let serverDraftPath: String?
    public let serverRevision: Int64?
    public let hasUnsyncedChanges: Bool?
    public let updatedAt: Date

    public init(
        id: String = UUID().uuidString,
        namespace: String,
        accountID: String,
        threadID: String? = nil,
        replyToMessageID: String? = nil,
        kind: String? = nil,
        suggestedRecipients: DraftReplyRecipients? = nil,
        to: [String] = [],
        cc: [String] = [],
        bcc: [String] = [],
        subject: String = "",
        bodyMarkdown: String = "",
        attachmentPaths: [String]? = nil,
        serverDraftPath: String? = nil,
        serverRevision: Int64? = nil,
        hasUnsyncedChanges: Bool? = nil,
        updatedAt: Date = .now
    ) {
        self.id = id
        self.namespace = namespace
        self.accountID = accountID
        self.threadID = threadID
        self.replyToMessageID = replyToMessageID
        self.kind = kind
        self.suggestedRecipients = suggestedRecipients
        self.to = to
        self.cc = cc
        self.bcc = bcc
        self.subject = subject
        self.bodyMarkdown = bodyMarkdown
        self.attachmentPaths = attachmentPaths
        self.serverDraftPath = serverDraftPath
        self.serverRevision = serverRevision
        self.hasUnsyncedChanges = hasUnsyncedChanges
        self.updatedAt = updatedAt
    }
}

public actor MxrCacheStore {
    nonisolated(unsafe) private var db: OpaquePointer?
    private let dbURL: URL
    private let imageCacheDir: URL

    public init(directory: URL? = nil) {
        let base = directory ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("MxrCache", isDirectory: true)
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        self.dbURL = base.appendingPathComponent("mxr-cache.sqlite")
        self.imageCacheDir = base.appendingPathComponent("inline-images", isDirectory: true)
        try? FileManager.default.createDirectory(at: imageCacheDir, withIntermediateDirectories: true)
        var handle: OpaquePointer?
        if sqlite3_open_v2(dbURL.path, &handle, SQLITE_OPEN_CREATE | SQLITE_OPEN_READWRITE | SQLITE_OPEN_FULLMUTEX, nil) == SQLITE_OK {
            self.db = handle
            Self.configureAndMigrate(handle)
        } else if let handle {
            sqlite3_close(handle)
        }
    }

    deinit {
        if let db {
            sqlite3_close(db)
        }
    }

    private static func configureAndMigrate(_ db: OpaquePointer?) {
        let statements = [
            "PRAGMA journal_mode = WAL;",
            "PRAGMA synchronous = NORMAL;",
            "PRAGMA cache_size = -1024;",
            "PRAGMA soft_heap_limit = 4194304;",
            """
            CREATE TABLE IF NOT EXISTS snapshots (
                namespace TEXT NOT NULL,
                cache_key TEXT NOT NULL,
                payload BLOB NOT NULL,
                updated_at REAL NOT NULL,
                PRIMARY KEY (namespace, cache_key)
            );
            """,
            """
            CREATE TABLE IF NOT EXISTS pending_actions (
                id TEXT PRIMARY KEY,
                namespace TEXT NOT NULL,
                kind TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                created_at REAL NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0
            );
            """,
            """
            CREATE TABLE IF NOT EXISTS local_drafts (
                id TEXT PRIMARY KEY,
                namespace TEXT NOT NULL,
                thread_id TEXT,
                payload BLOB NOT NULL,
                updated_at REAL NOT NULL
            );
            """,
            """
            CREATE TABLE IF NOT EXISTS search_docs (
                namespace TEXT NOT NULL,
                thread_id TEXT NOT NULL,
                account_id TEXT NOT NULL,
                sender TEXT NOT NULL,
                subject TEXT NOT NULL,
                snippet TEXT NOT NULL,
                date_ts REAL NOT NULL,
                unread INTEGER NOT NULL,
                PRIMARY KEY (namespace, thread_id)
            );
            """,
            """
            CREATE VIRTUAL TABLE IF NOT EXISTS search_fts USING fts5(
                namespace UNINDEXED,
                thread_id UNINDEXED,
                sender,
                subject,
                snippet
            );
            """
        ]
        for sql in statements {
            sqlite3_exec(db, sql, nil, nil, nil)
        }
    }

    public func saveSnapshot<T: Encodable>(_ value: T, key: String, namespace: String) {
        guard let db, let data = try? MxrJSON.makeEncoder().encode(value) else { return }
        let sql = """
        INSERT INTO snapshots (namespace, cache_key, payload, updated_at)
        VALUES (?1, ?2, ?3, ?4)
        ON CONFLICT(namespace, cache_key) DO UPDATE SET payload = excluded.payload, updated_at = excluded.updated_at;
        """
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        bindText(stmt, 2, key)
        data.withUnsafeBytes { raw in
            _ = sqlite3_bind_blob(stmt, 3, raw.baseAddress, Int32(data.count), unsafeBitCast(-1, to: sqlite3_destructor_type.self))
        }
        sqlite3_bind_double(stmt, 4, Date().timeIntervalSince1970)
        sqlite3_step(stmt)
    }

    public func snapshotUpdatedAt(key: String, namespace: String) -> Date? {
        guard let db else { return nil }
        let sql = "SELECT updated_at FROM snapshots WHERE namespace = ?1 AND cache_key = ?2 LIMIT 1;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return nil }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        bindText(stmt, 2, key)
        guard sqlite3_step(stmt) == SQLITE_ROW else { return nil }
        return Date(timeIntervalSince1970: sqlite3_column_double(stmt, 0))
    }

    public func loadSnapshot<T: Decodable>(_ type: T.Type, key: String, namespace: String) -> (value: T, updatedAt: Date)? {
        guard let db else { return nil }
        let sql = "SELECT payload, updated_at FROM snapshots WHERE namespace = ?1 AND cache_key = ?2 LIMIT 1;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return nil }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        bindText(stmt, 2, key)
        guard sqlite3_step(stmt) == SQLITE_ROW,
              let bytes = sqlite3_column_blob(stmt, 0) else { return nil }
        let length = Int(sqlite3_column_bytes(stmt, 0))
        let data = Data(bytes: bytes, count: length)
        let ts = sqlite3_column_double(stmt, 1)
        guard let decoded = try? MxrJSON.makeDecoder().decode(T.self, from: data) else { return nil }
        return (decoded, Date(timeIntervalSince1970: ts))
    }

    public func indexMessages(_ rows: [MxrMessageRow], namespace: String) {
        guard let db, !rows.isEmpty else { return }
        sqlite3_exec(db, "BEGIN IMMEDIATE TRANSACTION;", nil, nil, nil)
        defer { sqlite3_exec(db, "COMMIT;", nil, nil, nil) }

        let upsertSQL = """
        INSERT INTO search_docs (namespace, thread_id, account_id, sender, subject, snippet, date_ts, unread)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ON CONFLICT(namespace, thread_id) DO UPDATE SET
            account_id = excluded.account_id,
            sender = excluded.sender,
            subject = excluded.subject,
            snippet = excluded.snippet,
            date_ts = excluded.date_ts,
            unread = excluded.unread;
        """
        let delFtsSQL = "DELETE FROM search_fts WHERE namespace = ?1 AND thread_id = ?2;"
        let insFtsSQL = "INSERT INTO search_fts (namespace, thread_id, sender, subject, snippet) VALUES (?1, ?2, ?3, ?4, ?5);"

        var upStmt: OpaquePointer?
        var delStmt: OpaquePointer?
        var insStmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, upsertSQL, -1, &upStmt, nil) == SQLITE_OK,
              sqlite3_prepare_v2(db, delFtsSQL, -1, &delStmt, nil) == SQLITE_OK,
              sqlite3_prepare_v2(db, insFtsSQL, -1, &insStmt, nil) == SQLITE_OK else {
            sqlite3_finalize(upStmt)
            sqlite3_finalize(delStmt)
            sqlite3_finalize(insStmt)
            return
        }
        defer {
            sqlite3_finalize(upStmt)
            sqlite3_finalize(delStmt)
            sqlite3_finalize(insStmt)
        }

        for row in rows {
            sqlite3_reset(upStmt)
            bindText(upStmt, 1, namespace)
            bindText(upStmt, 2, row.thread_id)
            bindText(upStmt, 3, row.account_id)
            bindText(upStmt, 4, row.sender)
            bindText(upStmt, 5, row.subject)
            bindText(upStmt, 6, row.snippet)
            sqlite3_bind_double(upStmt, 7, row.date.timeIntervalSince1970)
            sqlite3_bind_int(upStmt, 8, row.unread ? 1 : 0)
            sqlite3_step(upStmt)

            sqlite3_reset(delStmt)
            bindText(delStmt, 1, namespace)
            bindText(delStmt, 2, row.thread_id)
            sqlite3_step(delStmt)

            sqlite3_reset(insStmt)
            bindText(insStmt, 1, namespace)
            bindText(insStmt, 2, row.thread_id)
            bindText(insStmt, 3, row.sender)
            bindText(insStmt, 4, row.subject)
            bindText(insStmt, 5, row.snippet)
            sqlite3_step(insStmt)
        }
    }

    public func searchOffline(query: String, namespace: String, limit: Int = 50) -> [CachedSearchRow] {
        guard let db else { return [] }
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return [] }
        let ftsTerms = trimmed
            .split(whereSeparator: { $0.isWhitespace })
            .map { token in
                let cleaned = token.replacingOccurrences(of: "\"", with: "")
                return "\"\(cleaned)\"*"
            }
            .joined(separator: " ")
        let sql = """
        SELECT d.thread_id, d.account_id, d.sender, d.subject, d.snippet, d.date_ts, d.unread
        FROM search_fts f
        JOIN search_docs d ON d.namespace = f.namespace AND d.thread_id = f.thread_id
        WHERE f.namespace = ?1 AND search_fts MATCH ?2
        ORDER BY d.date_ts DESC
        LIMIT ?3;
        """
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return [] }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        bindText(stmt, 2, ftsTerms)
        sqlite3_bind_int(stmt, 3, Int32(limit))

        var results: [CachedSearchRow] = []
        while sqlite3_step(stmt) == SQLITE_ROW {
            let threadID = readText(stmt, 0)
            let accountID = readText(stmt, 1)
            let sender = readText(stmt, 2)
            let subject = readText(stmt, 3)
            let snippet = readText(stmt, 4)
            let ts = sqlite3_column_double(stmt, 5)
            let unread = sqlite3_column_int(stmt, 6) != 0
            results.append(CachedSearchRow(
                id: threadID,
                threadID: threadID,
                accountID: accountID,
                sender: sender,
                subject: subject,
                snippet: snippet,
                date: Date(timeIntervalSince1970: ts),
                unread: unread
            ))
        }
        return results
    }

    public func enqueueAction(_ action: PendingActionRecord) {
        guard let db else { return }
        let sql = """
        INSERT OR REPLACE INTO pending_actions (id, namespace, kind, payload_json, created_at, attempts)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6);
        """
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, action.id)
        bindText(stmt, 2, action.namespace)
        bindText(stmt, 3, action.kind)
        bindText(stmt, 4, action.payloadJSON)
        sqlite3_bind_double(stmt, 5, action.createdAt.timeIntervalSince1970)
        sqlite3_bind_int(stmt, 6, Int32(action.attempts))
        sqlite3_step(stmt)
    }

    public func listPendingActions(namespace: String) -> [PendingActionRecord] {
        guard let db else { return [] }
        let sql = "SELECT id, namespace, kind, payload_json, created_at, attempts FROM pending_actions WHERE namespace = ?1 ORDER BY created_at ASC;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return [] }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        var out: [PendingActionRecord] = []
        while sqlite3_step(stmt) == SQLITE_ROW {
            out.append(PendingActionRecord(
                id: readText(stmt, 0),
                namespace: readText(stmt, 1),
                kind: readText(stmt, 2),
                payloadJSON: readText(stmt, 3),
                createdAt: Date(timeIntervalSince1970: sqlite3_column_double(stmt, 4)),
                attempts: Int(sqlite3_column_int(stmt, 5))
            ))
        }
        return out
    }

    public func removePendingAction(id: String) {
        guard let db else { return }
        let sql = "DELETE FROM pending_actions WHERE id = ?1;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, id)
        sqlite3_step(stmt)
    }

    @discardableResult
    public func saveLocalDraft(_ draft: LocalDraftRecord, replacing previousID: String? = nil) -> Bool {
        guard let db, let data = try? MxrJSON.makeEncoder().encode(draft),
              let size = Int32(exactly: data.count) else { return false }
        let sql = """
        INSERT INTO local_drafts (id, namespace, thread_id, payload, updated_at)
        VALUES (?1, ?2, ?3, ?4, ?5)
        ON CONFLICT(id) DO UPDATE SET thread_id = excluded.thread_id, payload = excluded.payload, updated_at = excluded.updated_at
        WHERE local_drafts.namespace = excluded.namespace;
        """
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return false }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, draft.id)
        bindText(stmt, 2, draft.namespace)
        if let tid = draft.threadID {
            bindText(stmt, 3, tid)
        } else {
            sqlite3_bind_null(stmt, 3)
        }
        let bound = data.withUnsafeBytes { raw in
            sqlite3_bind_blob(stmt, 4, raw.baseAddress, size, unsafeBitCast(-1, to: sqlite3_destructor_type.self))
        }
        guard bound == SQLITE_OK, sqlite3_bind_double(stmt, 5, draft.updatedAt.timeIntervalSince1970) == SQLITE_OK else { return false }
        guard let previousID, previousID != draft.id else {
            return sqlite3_step(stmt) == SQLITE_DONE && sqlite3_changes(db) == 1
        }
        guard sqlite3_exec(db, "BEGIN IMMEDIATE", nil, nil, nil) == SQLITE_OK else { return false }
        guard sqlite3_step(stmt) == SQLITE_DONE, sqlite3_changes(db) == 1,
              deleteLocalDraft(id: previousID, namespace: draft.namespace),
              sqlite3_exec(db, "COMMIT", nil, nil, nil) == SQLITE_OK else {
            sqlite3_exec(db, "ROLLBACK", nil, nil, nil)
            return false
        }
        return true
    }

    public func loadLocalDraft(forThread threadID: String, namespace: String) -> LocalDraftRecord? {
        guard let db else { return nil }
        let sql = "SELECT payload FROM local_drafts WHERE namespace = ?1 AND thread_id = ?2 ORDER BY updated_at DESC;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return nil }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        bindText(stmt, 2, threadID)
        while sqlite3_step(stmt) == SQLITE_ROW {
            guard let bytes = sqlite3_column_blob(stmt, 0) else { continue }
            let data = Data(bytes: bytes, count: Int(sqlite3_column_bytes(stmt, 0)))
            if let draft = try? MxrJSON.makeDecoder().decode(LocalDraftRecord.self, from: data),
               draft.kind == nil || draft.kind == "reply" || draft.kind == "reply_all" {
                return draft
            }
        }
        return nil
    }

    public func listLocalDrafts(namespace: String) -> [LocalDraftRecord] {
        guard let db else { return [] }
        let sql = "SELECT payload FROM local_drafts WHERE namespace = ?1 ORDER BY updated_at DESC;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return [] }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, namespace)
        var out: [LocalDraftRecord] = []
        while sqlite3_step(stmt) == SQLITE_ROW {
            if let bytes = sqlite3_column_blob(stmt, 0) {
                let data = Data(bytes: bytes, count: Int(sqlite3_column_bytes(stmt, 0)))
                if let draft = try? MxrJSON.makeDecoder().decode(LocalDraftRecord.self, from: data) {
                    out.append(draft)
                }
            }
        }
        return out
    }

    @discardableResult
    public func deleteLocalDraft(id: String, namespace: String) -> Bool {
        guard let db else { return false }
        let sql = "DELETE FROM local_drafts WHERE id = ?1 AND namespace = ?2;"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else { return false }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, id)
        bindText(stmt, 2, namespace)
        return sqlite3_step(stmt) == SQLITE_DONE
    }

    public func cacheInlineImage(_ data: Data, mimeType: String, key: String) {
        let safe = key.data(using: .utf8)?.base64EncodedString()
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "+", with: "-") ?? UUID().uuidString
        let dataURL = imageCacheDir.appendingPathComponent("\(safe).bin")
        let metaURL = imageCacheDir.appendingPathComponent("\(safe).mime")
        try? data.write(to: dataURL, options: .atomic)
        try? mimeType.write(to: metaURL, atomically: true, encoding: .utf8)
    }

    public func loadInlineImage(key: String) -> (Data, String)? {
        let safe = key.data(using: .utf8)?.base64EncodedString()
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "+", with: "-") ?? ""
        let dataURL = imageCacheDir.appendingPathComponent("\(safe).bin")
        let metaURL = imageCacheDir.appendingPathComponent("\(safe).mime")
        guard let data = try? Data(contentsOf: dataURL),
              let mime = try? String(contentsOf: metaURL, encoding: .utf8) else {
            return nil
        }
        return (data, mime)
    }

    public func clearNamespace(_ namespace: String) {
        guard let db else { return }
        let queries = [
            "DELETE FROM snapshots WHERE namespace = ?1;",
            "DELETE FROM pending_actions WHERE namespace = ?1;",
            "DELETE FROM local_drafts WHERE namespace = ?1;",
            "DELETE FROM search_docs WHERE namespace = ?1;",
            "DELETE FROM search_fts WHERE namespace = ?1;"
        ]
        for sql in queries {
            var stmt: OpaquePointer?
            if sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK {
                bindText(stmt, 1, namespace)
                sqlite3_step(stmt)
                sqlite3_finalize(stmt)
            }
        }
    }

    public func pruneStorage(maxThreadSnapshots: Int = 60, maxInlineImages: Int = 120) {
        if let db {
            let pruneThreads = """
                DELETE FROM snapshots
                WHERE cache_key LIKE 'thread:%'
                  AND rowid NOT IN (
                      SELECT rowid FROM snapshots
                      WHERE cache_key LIKE 'thread:%'
                      ORDER BY updated_at DESC
                      LIMIT \(max(10, maxThreadSnapshots))
                  );
                """
            sqlite3_exec(db, pruneThreads, nil, nil, nil)
            sqlite3_exec(db, "PRAGMA shrink_memory;", nil, nil, nil)
        }
        let fm = FileManager.default
        guard let urls = try? fm.contentsOfDirectory(
            at: imageCacheDir,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ) else {
            return
        }
        let binFiles = urls.filter { $0.pathExtension == "bin" }
        guard binFiles.count > maxInlineImages else { return }
        let sorted = binFiles.sorted { a, b in
            let da = (try? a.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let db = (try? b.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return da > db
        }
        for stale in sorted.dropFirst(maxInlineImages) {
            try? fm.removeItem(at: stale)
            let meta = stale.deletingPathExtension().appendingPathExtension("mime")
            try? fm.removeItem(at: meta)
        }
    }

    public func wipeAll() {
        guard let db else { return }
        sqlite3_exec(db, "DELETE FROM snapshots; DELETE FROM pending_actions; DELETE FROM local_drafts; DELETE FROM search_docs; DELETE FROM search_fts;", nil, nil, nil)
        try? FileManager.default.removeItem(at: imageCacheDir)
        try? FileManager.default.createDirectory(at: imageCacheDir, withIntermediateDirectories: true)
    }

    private func bindText(_ stmt: OpaquePointer?, _ index: Int32, _ value: String) {
        sqlite3_bind_text(stmt, index, value, -1, unsafeBitCast(-1, to: sqlite3_destructor_type.self))
    }

    private func readText(_ stmt: OpaquePointer?, _ index: Int32) -> String {
        guard let cstr = sqlite3_column_text(stmt, index) else { return "" }
        return String(cString: cstr)
    }
}
