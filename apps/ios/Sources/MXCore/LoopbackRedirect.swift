import Foundation

public enum LoopbackRedirect {
    public static let maxRequestHeadBytes = 16 * 1024

    public struct Request: Equatable, Sendable {
        public let method: String
        public let path: String
        public let query: [URLQueryItem]

        public init(method: String, path: String, query: [URLQueryItem]) {
            self.method = method
            self.path = path
            self.query = query
        }

        public func value(_ name: String) -> String? {
            query.first { $0.name == name }?.value
        }
    }

    public enum Outcome: Equatable, Sendable {
        case code(code: String, state: String)
        case denied(reason: String)
    }

    public enum Reply: Equatable, Sendable {
        case finished(Outcome)
        case ignored(status: Int)
    }

    public static func redirectURI(port: UInt16) -> String {
        "http://127.0.0.1:\(port)"
    }

    public static func headIsComplete(_ data: Data) -> Bool {
        data.range(of: Data("\r\n\r\n".utf8)) != nil
    }

    public static func parseRequestHead(_ data: Data) -> Request? {
        guard data.count <= maxRequestHeadBytes,
              let end = data.range(of: Data("\r\n".utf8)),
              let line = String(data: data[data.startIndex..<end.lowerBound], encoding: .utf8) else {
            return nil
        }
        let parts = line.split(separator: " ", omittingEmptySubsequences: false)
        guard parts.count == 3,
              parts[2].hasPrefix("HTTP/1."),
              parts[1].hasPrefix("/"),
              let components = URLComponents(string: "http://127.0.0.1\(parts[1])") else {
            return nil
        }
        return Request(
            method: String(parts[0]),
            path: components.path.isEmpty ? "/" : components.path,
            query: components.queryItems ?? []
        )
    }

    public static func reply(to request: Request, expectedState: String) -> Reply {
        guard request.method == "GET", request.path == "/" else { return .ignored(status: 404) }
        guard let state = request.value("state"), statesMatch(state, expectedState) else {
            return .ignored(status: 400)
        }
        if let error = request.value("error"), !error.isEmpty {
            return .finished(.denied(reason: error))
        }
        guard let code = request.value("code"), !code.isEmpty else { return .ignored(status: 400) }
        return .finished(.code(code: code, state: state))
    }

    public static func statesMatch(_ received: String, _ expected: String) -> Bool {
        let lhs = Array(received.utf8)
        let rhs = Array(expected.utf8)
        guard !rhs.isEmpty, lhs.count == rhs.count else { return false }
        var difference: UInt8 = 0
        for index in lhs.indices {
            difference |= lhs[index] ^ rhs[index]
        }
        return difference == 0
    }

    public static func expectedState(authURL: URL, port: UInt16) -> String? {
        guard let components = URLComponents(url: authURL, resolvingAgainstBaseURL: false),
              components.scheme == "https",
              let items = components.queryItems,
              items.first(where: { $0.name == "redirect_uri" })?.value == redirectURI(port: port),
              items.first(where: { $0.name == "code_challenge_method" })?.value == "S256",
              let state = items.first(where: { $0.name == "state" })?.value,
              !state.isEmpty else {
            return nil
        }
        return state
    }

    public static func response(for reply: Reply) -> Data {
        let status: Int
        let title: String
        let body: String
        switch reply {
        case .finished(.code):
            status = 200
            title = "Signed in"
            body = "mxr has your Google sign-in. You can go back to mxr."
        case .finished(.denied):
            status = 200
            title = "Sign-in stopped"
            body = "Google did not give mxr access. Go back to mxr to try again."
        case .ignored(let code):
            status = code
            title = "Not found"
            body = "This page is only for mxr sign-in."
        }
        let html = """
        <!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>\(title)</title></head>\
        <body style="font-family:-apple-system,system-ui,sans-serif;padding:32px;line-height:1.4"><h1 style="font-size:22px">\(title)</h1><p>\(body)</p></body></html>
        """
        let payload = Data(html.utf8)
        let reason = status == 200 ? "OK" : (status == 404 ? "Not Found" : "Bad Request")
        let head = "HTTP/1.1 \(status) \(reason)\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: \(payload.count)\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        return Data(head.utf8) + payload
    }
}
