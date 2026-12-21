import Foundation
import SafariServices
import SwiftUI
import WebKit

public enum EmailCanvasMode: String, CaseIterable, Codable, Sendable, Identifiable {
    case themed
    case lightPage
    case original

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .themed: return "Themed"
        case .lightPage: return "Light page"
        case .original: return "Original"
        }
    }
}

public struct EmailHTMLAnalysis: Sendable {
    public let isComplexHTML: Bool
    public let blockedHosts: [String]
    public let trackerCount: Int
    public let hasQuotedText: Bool
    public let sanitizedHTML: String
    public let cidSources: [String]

    private static let trackerHints = [
        "open.", "track.", "pixel.", "beacon.", "mailchimp", "list-manage",
        "sendgrid", "substack", "hubspot", "klaviyo", "intercom", "doubleclick",
        "mixpanel", "segment", "mailgun", "sparkpost", "postmark", "constantcontact"
    ]

    public static func analyze(
        rawHTML: String,
        allowRemoteImages: Bool,
        showQuotedText: Bool
    ) -> EmailHTMLAnalysis {
        let lower = rawHTML.lowercased()
        let hasTable = lower.contains("<table")
        let hasBg = lower.contains("bgcolor") || lower.contains("background-color") || lower.contains("background:")
        let imgMatches = matches(pattern: #"<img\b[^>]*>"#, in: rawHTML)
        let isComplex = hasTable || hasBg || imgMatches.count > 2

        var hosts: Set<String> = []
        var trackers = 0
        var cids: [String] = []
        var working = rawHTML

        working = replaceRegex(pattern: #"<script\b[^>]*>[\s\S]*?</script>"#, in: working, with: "")
        working = replaceRegex(pattern: #"<iframe\b[^>]*>[\s\S]*?</iframe>"#, in: working, with: "")
        working = replaceRegex(pattern: #"<object\b[^>]*>[\s\S]*?</object>"#, in: working, with: "")
        working = replaceRegex(pattern: #"<form\b[^>]*>[\s\S]*?</form>"#, in: working, with: "")
        working = replaceRegex(pattern: #"\son[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#, in: working, with: "")

        let imgSrcRegex = try? NSRegularExpression(
            pattern: #"(<img\b[^>]*\bsrc\s*=\s*)(["'])([^"']+)\2([^>]*>)"#,
            options: [.caseInsensitive]
        )
        if let imgSrcRegex {
            let ns = working as NSString
            let all = imgSrcRegex.matches(in: working, range: NSRange(location: 0, length: ns.length))
            var rebuilt = ""
            var cursor = 0
            for m in all {
                rebuilt += ns.substring(with: NSRange(location: cursor, length: m.range.location - cursor))
                let prefix = ns.substring(with: m.range(at: 1))
                let quote = ns.substring(with: m.range(at: 2))
                let src = ns.substring(with: m.range(at: 3))
                let suffix = ns.substring(with: m.range(at: 4))
                let fullTag = ns.substring(with: m.range).lowercased()

                if src.lowercased().hasPrefix("cid:") {
                    let cidValue = String(src.dropFirst(4))
                    cids.append(src)
                    let encoded = cidValue.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? cidValue
                    rebuilt += "\(prefix)\(quote)mxr-cid://asset/\(encoded)\(quote)\(suffix)"
                } else if src.lowercased().hasPrefix("http://") || src.lowercased().hasPrefix("https://") {
                    let host = URL(string: src)?.host?.lowercased() ?? "remote"
                    let isPixel = fullTag.contains("width=\"1\"") || fullTag.contains("height=\"1\"")
                        || fullTag.contains("width:1px") || fullTag.contains("height:1px")
                        || trackerHints.contains(where: { host.contains($0) || src.lowercased().contains($0) })
                    if isPixel {
                        trackers += 1
                        hosts.insert(host)
                    } else if !allowRemoteImages {
                        hosts.insert(host)
                    } else {
                        rebuilt += ns.substring(with: m.range)
                    }
                } else {
                    rebuilt += ns.substring(with: m.range)
                }
                cursor = m.range.location + m.range.length
            }
            rebuilt += ns.substring(from: cursor)
            working = rebuilt
        }

        let hasQuote = lower.contains("gmail_quote")
            || lower.contains("yahoo_quoted")
            || lower.contains("type=\"cite\"")
            || lower.contains("divrplyfwdmsg")
            || lower.contains("<blockquote")

        if !showQuotedText && hasQuote {
            working += """
            <style>
            .gmail_quote, .yahoo_quoted, blockquote[type="cite"], #divRplyFwdMsg { display: none !important; }
            </style>
            """
        }

        return EmailHTMLAnalysis(
            isComplexHTML: isComplex,
            blockedHosts: Array(hosts).sorted(),
            trackerCount: trackers,
            hasQuotedText: hasQuote,
            sanitizedHTML: working,
            cidSources: cids
        )
    }

    private static func matches(pattern: String, in text: String) -> [NSTextCheckingResult] {
        guard let regex = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return [] }
        return regex.matches(in: text, range: NSRange(location: 0, length: (text as NSString).length))
    }

    private static func replaceRegex(pattern: String, in text: String, with replacement: String) -> String {
        guard let regex = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return text }
        return regex.stringByReplacingMatches(
            in: text,
            range: NSRange(location: 0, length: (text as NSString).length),
            withTemplate: replacement
        )
    }
}

@MainActor
public final class MxrCIDSchemeHandler: NSObject, WKURLSchemeHandler {
    private let messageID: String
    private let apiClient: MxrAPIClient?
    private let cache: MxrCacheStore?
    private var activeTasks: [ObjectIdentifier: Task<Void, Never>] = [:]
    private var stoppedTasks: Set<ObjectIdentifier> = []

    public init(messageID: String, apiClient: MxrAPIClient?, cache: MxrCacheStore?) {
        self.messageID = messageID
        self.apiClient = apiClient
        self.cache = cache
    }

    public func webView(_ webView: WKWebView, start urlSchemeTask: any WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url else {
            urlSchemeTask.didFailWithError(URLError(.badURL))
            return
        }
        let rawPath = url.path.hasPrefix("/") ? String(url.path.dropFirst()) : url.path
        let cid = rawPath.removingPercentEncoding ?? rawPath
        let source = "cid:\(cid)"
        let cacheKey = "\(messageID)::\(source)"
        let id = ObjectIdentifier(urlSchemeTask)
        stoppedTasks.remove(id)
        let work = Task { [weak self] in
            guard let self else { return }
            if let cached = await self.cache?.loadInlineImage(key: cacheKey) {
                self.finishIfActive(id: id, task: urlSchemeTask, url: url, data: cached.0, mime: cached.1)
                return
            }
            if let fetched = try? await self.apiClient?.fetchInlineImage(messageID: self.messageID, source: source) {
                await self.cache?.cacheInlineImage(fetched.0, mimeType: fetched.1, key: cacheKey)
                self.finishIfActive(id: id, task: urlSchemeTask, url: url, data: fetched.0, mime: fetched.1)
                return
            }
            self.failIfActive(id: id, task: urlSchemeTask, error: URLError(.fileDoesNotExist))
        }
        activeTasks[id] = work
    }

    public func webView(_ webView: WKWebView, stop urlSchemeTask: any WKURLSchemeTask) {
        let id = ObjectIdentifier(urlSchemeTask)
        stoppedTasks.insert(id)
        activeTasks.removeValue(forKey: id)?.cancel()
    }

    public func cancelAll() {
        for task in activeTasks.values {
            task.cancel()
        }
        activeTasks.removeAll()
        stoppedTasks.removeAll()
    }

    private func takeActivePermit(id: ObjectIdentifier) -> Bool {
        activeTasks.removeValue(forKey: id)
        return stoppedTasks.remove(id) == nil
    }

    private func finishIfActive(id: ObjectIdentifier, task: any WKURLSchemeTask, url: URL, data: Data, mime: String) {
        guard !Task.isCancelled, takeActivePermit(id: id) else { return }
        let response = URLResponse(url: url, mimeType: mime, expectedContentLength: data.count, textEncodingName: nil)
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    private func failIfActive(id: ObjectIdentifier, task: any WKURLSchemeTask, error: Error) {
        guard !Task.isCancelled, takeActivePermit(id: id) else { return }
        task.didFailWithError(error)
    }
}

public struct EmailHTMLWebView: UIViewRepresentable {
    public let messageID: String
    public let html: String
    public let canvasMode: EmailCanvasMode
    public let isDarkTheme: Bool
    public let themeDeskHex: String
    public let themeLampHex: String
    public let themeTextHex: String
    public let themeSignalHex: String
    public let allowRemoteImages: Bool
    public let showQuotedText: Bool
    public let apiClient: MxrAPIClient?
    public let cacheStore: MxrCacheStore?
    @Binding public var contentHeight: CGFloat
    public let onOpenURL: (URL) -> Void

    public init(
        messageID: String,
        html: String,
        canvasMode: EmailCanvasMode,
        isDarkTheme: Bool,
        themeDeskHex: String,
        themeLampHex: String,
        themeTextHex: String,
        themeSignalHex: String,
        allowRemoteImages: Bool,
        showQuotedText: Bool,
        apiClient: MxrAPIClient?,
        cacheStore: MxrCacheStore?,
        contentHeight: Binding<CGFloat>,
        onOpenURL: @escaping (URL) -> Void
    ) {
        self.messageID = messageID
        self.html = html
        self.canvasMode = canvasMode
        self.isDarkTheme = isDarkTheme
        self.themeDeskHex = themeDeskHex
        self.themeLampHex = themeLampHex
        self.themeTextHex = themeTextHex
        self.themeSignalHex = themeSignalHex
        self.allowRemoteImages = allowRemoteImages
        self.showQuotedText = showQuotedText
        self.apiClient = apiClient
        self.cacheStore = cacheStore
        self._contentHeight = contentHeight
        self.onOpenURL = onOpenURL
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        let cidHandler = MxrCIDSchemeHandler(messageID: messageID, apiClient: apiClient, cache: cacheStore)
        config.setURLSchemeHandler(cidHandler, forURLScheme: "mxr-cid")
        context.coordinator.cidHandler = cidHandler

        let webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = context.coordinator
        webView.isOpaque = false
        webView.backgroundColor = .clear
        webView.scrollView.isScrollEnabled = false
        webView.scrollView.bounces = false
        context.coordinator.observeContentSize(of: webView)
        return webView
    }

    public static func dismantleUIView(_ webView: WKWebView, coordinator: Coordinator) {
        coordinator.teardown()
        webView.stopLoading()
        webView.navigationDelegate = nil
        webView.loadHTMLString("", baseURL: nil)
    }

    public func updateUIView(_ webView: WKWebView, context: Context) {
        context.coordinator.parent = self
        let renderKey = "\(messageID)|\(canvasMode.rawValue)|\(isDarkTheme)|\(allowRemoteImages)|\(showQuotedText)|\(html.hashValue)"
        guard context.coordinator.lastRenderKey != renderKey else { return }
        context.coordinator.lastRenderKey = renderKey

        let analysis = EmailHTMLAnalysis.analyze(
            rawHTML: html,
            allowRemoteImages: allowRemoteImages,
            showQuotedText: showQuotedText
        )
        let imgSrc = allowRemoteImages ? "mxr-cid: data: https: http:" : "mxr-cid: data:"
        let csp = "default-src 'none'; img-src \(imgSrc); style-src 'unsafe-inline'; font-src data:;"

        let canvasCSS: String
        switch canvasMode {
        case .themed:
            canvasCSS = """
            :root { color-scheme: \(isDarkTheme ? "dark" : "light"); }
            html, body {
                margin: 0; padding: 8px 0;
                background: \(themeLampHex) !important;
                color: \(themeTextHex) !important;
                font-family: -apple-system, BlinkMacSystemFont, sans-serif;
                font-size: 17px; line-height: 1.55;
                word-wrap: break-word; overflow-wrap: anywhere;
            }
            a { color: \(themeSignalHex) !important; }
            img { max-width: 100% !important; height: auto !important; }
            table { max-width: 100% !important; }
            blockquote { margin: 8px 0; padding-left: 12px; border-left: 2px solid \(themeSignalHex); opacity: 0.85; }
            """
        case .lightPage:
            let bg = isDarkTheme ? "#ece9e4" : "#f8f5f2"
            canvasCSS = """
            :root { color-scheme: light; }
            html, body {
                margin: 0; padding: 14px;
                background: \(bg);
                color: #28221a;
                font-family: -apple-system, BlinkMacSystemFont, sans-serif;
                font-size: 16px; line-height: 1.5;
                word-wrap: break-word;
            }
            img { max-width: 100% !important; height: auto !important; }
            table { max-width: 100% !important; }
            """
        case .original:
            canvasCSS = """
            :root { color-scheme: light dark; }
            html, body {
                margin: 0; padding: 12px;
                background: #fdfeff;
                color: #10263b;
                font-family: -apple-system, BlinkMacSystemFont, sans-serif;
                font-size: 16px; line-height: 1.5;
                word-wrap: break-word;
            }
            img { max-width: 100% !important; height: auto !important; }
            """
        }

        let document = """
        <!DOCTYPE html>
        <html>
        <head>
        <meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1.0, maximum-scale=3.0">
        <meta http-equiv="Content-Security-Policy" content="\(csp)">
        <style>\(canvasCSS)</style>
        </head>
        <body>\(analysis.sanitizedHTML)</body>
        </html>
        """
        webView.loadHTMLString(document, baseURL: nil)
    }

    @MainActor
    public final class Coordinator: NSObject, WKNavigationDelegate {
        var parent: EmailHTMLWebView
        var lastRenderKey: String = ""
        weak var cidHandler: MxrCIDSchemeHandler?
        private var sizeObservation: NSKeyValueObservation?

        init(parent: EmailHTMLWebView) {
            self.parent = parent
        }

        func teardown() {
            sizeObservation?.invalidate()
            sizeObservation = nil
            cidHandler?.cancelAll()
            cidHandler = nil
        }

        func observeContentSize(of webView: WKWebView) {
            sizeObservation = webView.scrollView.observe(\.contentSize, options: [.new]) { [weak self] _, change in
                guard let size = change.newValue, size.height > 20 else { return }
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    let clamped = min(max(size.height, 44), 12000)
                    if abs(self.parent.contentHeight - clamped) > 2 {
                        self.parent.contentHeight = clamped
                    }
                }
            }
        }

        public func webView(
            _ webView: WKWebView,
            decidePolicyFor navigationAction: WKNavigationAction,
            decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
        ) {
            if navigationAction.navigationType == .linkActivated, let url = navigationAction.request.url {
                let cleaned = Self.stripTrackingParams(from: url)
                parent.onOpenURL(cleaned)
                decisionHandler(.cancel)
                return
            }
            decisionHandler(.allow)
        }

        public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            let h = webView.scrollView.contentSize.height
            if h > 20 {
                parent.contentHeight = min(max(h, 44), 12000)
            }
        }

        private static func stripTrackingParams(from url: URL) -> URL {
            guard var components = URLComponents(url: url, resolvingAgainstBaseURL: false),
                  let items = components.queryItems, !items.isEmpty else {
                return url
            }
            let dropPrefixes = ["utm_", "mc_cid", "mc_eid", "fbclid", "gclid", "vero_id"]
            let filtered = items.filter { item in
                let name = item.name.lowercased()
                return !dropPrefixes.contains(where: { name.hasPrefix($0) })
            }
            components.queryItems = filtered.isEmpty ? nil : filtered
            return components.url ?? url
        }
    }
}

public struct SafariSheetView: UIViewControllerRepresentable {
    public let url: URL

    public init(url: URL) {
        self.url = url
    }

    public func makeUIViewController(context: Context) -> SFSafariViewController {
        SFSafariViewController(url: url)
    }

    public func updateUIViewController(_ uiViewController: SFSafariViewController, context: Context) {}
}
