import AppKit
import WebKit
import UniformTypeIdentifiers
import EventKit

// MARK: - 使用者資料夾（主題 / 小工具 / 版面）

enum DeckPaths {
    static let defaultsKey = "deckRoot"

    /// 優先使用 `defaults write com.local.neondeck deckRoot <path>` 指定的資料夾（開發時指向專案的 desktop/），
    /// 否則用 ~/Library/Application Support/NeonDeck（第一次啟動時從 App 內建範本複製）。
    static func resolveRoot() -> URL {
        let fm = FileManager.default
        if let p = UserDefaults.standard.string(forKey: defaultsKey),
           fm.fileExists(atPath: (p as NSString).appendingPathComponent("index.html")) {
            return URL(fileURLWithPath: p, isDirectory: true)
        }
        let support = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("NeonDeck", isDirectory: true)
        if !fm.fileExists(atPath: support.appendingPathComponent("index.html").path),
           let bundled = Bundle.main.url(forResource: "desktop", withExtension: nil) {
            try? fm.createDirectory(at: support.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? fm.removeItem(at: support)
            try? fm.copyItem(at: bundled, to: support)
        }
        return support
    }
}

// MARK: - deck:// 協定：把資料夾當成同源網站提供（ES module / 動態 import 才能正常運作）

final class DeckSchemeHandler: NSObject, WKURLSchemeHandler {
    let root: URL
    init(root: URL) { self.root = root.standardizedFileURL }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        var path = url.path
        if path.isEmpty || path == "/" { path = "/index.html" }
        let file = root.appendingPathComponent(String(path.dropFirst())).standardizedFileURL
        guard file.path.hasPrefix(root.path), let data = try? Data(contentsOf: file) else {
            task.didFailWithError(URLError(.fileDoesNotExist)); return
        }
        let headers = ["Content-Type": Self.mime(file.pathExtension), "Cache-Control": "no-store"]
        let resp = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers)!
        task.didReceive(resp)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}

    static func mime(_ ext: String) -> String {
        switch ext.lowercased() {
        case "html": return "text/html; charset=utf-8"
        case "js", "mjs": return "text/javascript; charset=utf-8"
        case "css": return "text/css; charset=utf-8"
        case "json": return "application/json; charset=utf-8"
        case "svg": return "image/svg+xml"
        default: return UTType(filenameExtension: ext)?.preferredMIMEType ?? "application/octet-stream"
        }
    }
}

// MARK: - 桌面視窗與 WebView（免先點桌面、第一下點擊即生效）

final class DeckWebView: WKWebView {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

final class DesktopWindow: NSPanel {
    override var canBecomeKey: Bool { true }   // 讓輸入框（新增提醒、鬧鐘）可以打字
    override var canBecomeMain: Bool { false }
}

// MARK: - 單一螢幕實例（延伸螢幕時每塊螢幕一個視窗，彼此鏡像同步）

@MainActor
final class DeckScreen {
    let id: String
    let window: DesktopWindow
    let webView: DeckWebView
    var ready = false
    var hitRects: [CGRect] = []
    var subscriptions = Set<String>()
    var wasHovering = false
    var lastHoverPoint: CGPoint = .init(x: -9999, y: -9999)

    init(id: String, window: DesktopWindow, webView: DeckWebView) {
        self.id = id
        self.window = window
        self.webView = webView
    }
}

// MARK: - 控制器：多螢幕視窗 + WebView + JS 橋接 + 鏡像同步 + 推送排程

@MainActor
final class DeckController: NSObject, WKScriptMessageHandlerWithReply, WKNavigationDelegate {
    let root: URL
    private(set) var screens: [DeckScreen] = []
    let stats = StatsService()
    let eventKit = EventKitService()
    lazy var gitSummary = GitSummaryService(deckRoot: root)

    private var watcher: FileWatcher?
    private var timer: Timer?
    private var gitTimer: Timer?
    private var tickCount = 0
    private var wasActive = false
    private var lastWrittenLayout: Data?
    private var sharedUIState: [String: Any] = [:]

    private(set) var isVisible = true
    private(set) var editMode = false
    private(set) var currentTheme = "v4-monolith-zen"
    var onStateChange: (() -> Void)?

    var layoutURL: URL { root.appendingPathComponent("layout.json") }

    override init() {
        root = DeckPaths.resolveRoot()
        super.init()
    }

    func start() {
        applySavedGitConfig()
        syncScreens()

        eventKit.onChange = { [weak self] in
            self?.sendAll("calendarChanged", [:])
            self?.sendAll("remindersChanged", [:])
        }
        watcher = FileWatcher(path: root.path) { [weak self] paths in
            MainActor.assumeIsolated { self?.filesChanged(paths) }
        }
        let t = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        t.tolerance = 0.2
        RunLoop.main.add(t, forMode: .common)
        timer = t

        // 啟動時先做一次 Git 檢查（24h 內有快取不會重跑 AI），之後每小時檢查一次是否滿 24h
        triggerGitSummary(force: false)
        let gt = Timer(timeInterval: 3600, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.triggerGitSummary(force: false) }
        }
        gt.tolerance = 60
        RunLoop.main.add(gt, forMode: .common)
        gitTimer = gt

        NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification,
                                               object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.syncScreens() }
        }
        startPassthrough()
    }

    private func applySavedGitConfig() {
        if let obj = readLayout() as? [String: Any],
           let widgets = obj["widgets"] as? [String: Any] {
            for (_, v) in widgets {
                if let w = v as? [String: Any],
                   (w["type"] as? String) == "gitlog",
                   let cfg = w["config"] as? [String: Any] {
                    gitSummary.updateConfig(cfg)
                    break
                }
            }
        }
    }

    func triggerGitSummary(force: Bool) {
        gitSummary.refresh(force: force) { [weak self] payload in
            Task { @MainActor in
                self?.sendAll("gitSummary", payload)
            }
        }
    }

    // MARK: 多螢幕視窗管理（延伸螢幕自動鏡像同步）

    private func makeScreen(for nsScreen: NSScreen, index: Int) -> DeckScreen {
        let cfg = WKWebViewConfiguration()
        cfg.setURLSchemeHandler(DeckSchemeHandler(root: root), forURLScheme: "deck")
        cfg.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: "deck")
        cfg.mediaTypesRequiringUserActionForPlayback = []

        let wv = DeckWebView(frame: .zero, configuration: cfg)
        wv.setValue(false, forKey: "drawsBackground")   // 讓主題可以用透明背景透出系統桌布
        wv.isInspectable = true                          // Safari ▸ 開發 ▸ 可以檢查元素、調 CSS
        wv.navigationDelegate = self

        let w = DesktopWindow(contentRect: nsScreen.frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        w.isOpaque = false
        w.backgroundColor = .clear
        w.hasShadow = false
        w.isFloatingPanel = false
        w.hidesOnDeactivate = false                      // 切換到其他 App 時絕對不能隱藏桌面
        w.becomesKeyOnlyIfNeeded = true                  // 點按鈕直接觸發，不需先點一次啟用視窗
        w.acceptsMouseMovedEvents = true
        w.level = NSWindow.Level(rawValue: Int(CGWindowLevelForKey(.desktopIconWindow)) + 1)
        w.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle]
        w.ignoresMouseEvents = !captureAll
        w.contentView = wv
        w.setFrame(nsScreen.frame, display: true)
        if isVisible { w.orderFrontRegardless() }

        let sid = "screen-\(index)-\(UUID().uuidString.prefix(6))"
        let ds = DeckScreen(id: sid, window: w, webView: wv)
        wv.load(URLRequest(url: URL(string: "deck://app/index.html")!))
        return ds
    }

    func syncScreens() {
        let targets = NSScreen.screens
        guard !targets.isEmpty else { return }

        // 縮減多餘的螢幕視窗（外接螢幕拔除）
        while screens.count > targets.count {
            let removed = screens.removeLast()
            removed.webView.configuration.userContentController.removeScriptMessageHandler(forName: "deck")
            removed.window.orderOut(nil)
            removed.window.close()
        }

        // 更新既有視窗的位置與尺寸
        for (i, nsScreen) in targets.enumerated() {
            if i < screens.count {
                screens[i].window.setFrame(nsScreen.frame, display: true)
                if isVisible { screens[i].window.orderFrontRegardless() }
            } else {
                screens.append(makeScreen(for: nsScreen, index: i))
            }
        }
        updatePassthrough()
        DeckLog.write("syncScreens: \(screens.count) display(s) active")
    }

    func setVisible(_ v: Bool) {
        isVisible = v
        for s in screens {
            if v { s.window.orderFrontRegardless() } else { s.window.orderOut(nil) }
        }
        onStateChange?()
    }

    func reload() {
        captureAll = false
        for s in screens {
            s.ready = false
            s.subscriptions.removeAll()
            s.hitRects = []
            s.webView.reload()
        }
        updatePassthrough()
    }

    private func screen(for webView: WKWebView) -> DeckScreen? {
        screens.first { $0.webView === webView }
    }

    private var allSubscriptions: Set<String> {
        var out = Set<String>()
        for s in screens { out.formUnion(s.subscriptions) }
        return out
    }

    // MARK: 空白處穿透 + 免點擊全域懸停（縮小其他 App 回到桌面，滑鼠一移過去就展開）

    private var captureAll = false          // 編輯模式：整個畫面都要能拖曳
    private var mouseMonitor: Any?
    private var hoverPoll: Timer?

    private func startPassthrough() {
        for s in screens { s.window.ignoresMouseEvents = true }
        mouseMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.mouseMoved, .leftMouseDragged, .rightMouseDragged]) { [weak self] _ in
            MainActor.assumeIsolated { self?.updatePassthrough() }
        }
    }

    /// 判斷滑鼠所在位置是否直接看得到桌面（沒被其他一般 App 視窗蓋住）。
    /// 查詢單一頂層視窗 ID（O(1)），完全不掃描全系統視窗。
    private func isDesktopUnobstructed(at m: CGPoint, on s: DeckScreen) -> Bool {
        let topID = NSWindow.windowNumber(at: m, belowWindowWithWindowNumber: 0)
        if topID <= 0 || topID == s.window.windowNumber { return true }
        if screens.contains(where: { $0.window.windowNumber == topID }) { return true }
        guard let list = CGWindowListCopyWindowInfo([.optionIncludingWindow], CGWindowID(topID)) as? [[String: Any]],
              let info = list.first,
              let layer = info[kCGWindowLayer as String] as? Int else { return false }
        // 一般 App 視窗在 layer >= 0；系統桌布與桌面圖示層在 layer < 0
        return layer < 0
    }

    private func updatePassthrough() {
        let m = NSEvent.mouseLocation
        var anyInside = false

        for s in screens {
            let f = s.window.frame
            let onThisScreen = f.contains(m)
            let p = CGPoint(x: m.x - f.minX, y: f.maxY - m.y)   // 轉成網頁座標（左上為原點）

            let inside: Bool
            if captureAll {
                inside = true
            } else if onThisScreen {
                let inHit = s.hitRects.contains { $0.insetBy(dx: -14, dy: -14).contains(p) }
                inside = inHit && isDesktopUnobstructed(at: m, on: s)
            } else {
                inside = false
            }

            if s.window.ignoresMouseEvents == inside { s.window.ignoresMouseEvents = !inside }
            if inside { anyInside = true }

            // 原生懸停座標推送：即使 L-Deck 不是前景 App，移上光柱也會立刻展開
            if !captureAll && s.ready {
                if inside {
                    let dx = abs(p.x - s.lastHoverPoint.x)
                    let dy = abs(p.y - s.lastHoverPoint.y)
                    if !s.wasHovering || dx >= 2 || dy >= 2 {
                        s.wasHovering = true
                        s.lastHoverPoint = p
                        send(s, "nativeHover", ["x": p.x, "y": p.y, "inside": true])
                    }
                } else if s.wasHovering {
                    s.wasHovering = false
                    s.lastHoverPoint = CGPoint(x: -9999, y: -9999)
                    send(s, "nativeHover", ["x": p.x, "y": p.y, "inside": false])
                }
            }
        }

        if anyInside && !captureAll && hoverPoll == nil {
            let t = Timer(timeInterval: 0.04, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.updatePassthrough() }
            }
            RunLoop.main.add(t, forMode: .common)
            hoverPoll = t
        } else if (!anyInside || captureAll), let t = hoverPoll {
            t.invalidate(); hoverPoll = nil
        }
    }

    // MARK: Swift → JS（單一或全部螢幕廣播）

    func send(_ screen: DeckScreen, _ channel: String, _ payload: Any) {
        guard screen.ready,
              let data = try? JSONSerialization.data(withJSONObject: ["c": channel, "p": payload]),
              let json = String(data: data, encoding: .utf8) else { return }
        screen.webView.evaluateJavaScript("window.__deck&&window.__deck.receive(\(json))", completionHandler: nil)
    }

    func sendAll(_ channel: String, _ payload: Any, except excluded: DeckScreen? = nil) {
        guard let data = try? JSONSerialization.data(withJSONObject: ["c": channel, "p": payload]),
              let json = String(data: data, encoding: .utf8) else { return }
        let js = "window.__deck&&window.__deck.receive(\(json))"
        for s in screens where s.ready && s !== excluded {
            s.webView.evaluateJavaScript(js, completionHandler: nil)
        }
    }

    func setEditMode(_ on: Bool, notifyJS: Bool = true, except excluded: DeckScreen? = nil) {
        editMode = on
        captureAll = on
        updatePassthrough()
        if notifyJS { sendAll("editMode", on, except: excluded) }
        if on {
            NSApp.activate(ignoringOtherApps: true)
            screens.first?.window.makeKey()
        }
        onStateChange?()
    }

    func addWidget(_ type: String) {
        if let primary = screens.first {
            send(primary, "addWidget", type)
        }
        if !editMode { setEditMode(true) }
    }

    func setTheme(_ name: String) {
        currentTheme = name
        sendAll("setTheme", name)
        onStateChange?()
    }

    func refreshDisk() { sendAll("disk", stats.disk()) }

    private func openTarget(_ target: String, completion: @escaping @MainActor (Bool) -> Void) {
        let cfg = NSWorkspace.OpenConfiguration()
        cfg.activates = true
        cfg.hidesOthers = false

        if target.hasPrefix("/") || target.hasPrefix("~") {
            let expanded = (target as NSString).expandingTildeInPath
            guard FileManager.default.fileExists(atPath: expanded) else {
                DeckLog.write("open: path not found: \(expanded)")
                completion(false)
                return
            }
            let url = URL(fileURLWithPath: expanded)
            if url.pathExtension.lowercased() == "app" {
                NSWorkspace.shared.openApplication(at: url, configuration: cfg) { app, err in
                    Task { @MainActor in
                        if let app {
                            app.unhide()
                            app.activate(options: .activateAllWindows)
                            completion(true)
                            return
                        }
                        DeckLog.write("openApplication failed: \(expanded) -> \(err?.localizedDescription ?? "unknown")")
                        Self.fallbackOpen(args: ["-a", expanded], completion: completion)
                    }
                }
            } else {
                NSWorkspace.shared.open(url, configuration: cfg) { _, err in
                    Task { @MainActor in
                        if let err {
                            DeckLog.write("open file failed: \(expanded) -> \(err.localizedDescription)")
                            Self.fallbackOpen(args: [expanded], completion: completion)
                        } else {
                            completion(true)
                        }
                    }
                }
            }
            return
        }

        guard let url = URL(string: target) else {
            DeckLog.write("open: invalid url: \(target)")
            completion(false)
            return
        }
        NSWorkspace.shared.open(url, configuration: cfg) { _, err in
            Task { @MainActor in
                if let err {
                    DeckLog.write("open url failed: \(target) -> \(err.localizedDescription)")
                    completion(false)
                } else {
                    completion(true)
                }
            }
        }
    }

    private static func fallbackOpen(args: [String], completion: @escaping @MainActor (Bool) -> Void) {
        Task.detached {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            p.arguments = args
            let ok: Bool
            do {
                try p.run()
                p.waitUntilExit()
                ok = (p.terminationStatus == 0)
            } catch {
                DeckLog.write("fallback /usr/bin/open failed: \(error.localizedDescription)")
                ok = false
            }
            await MainActor.run { completion(ok) }
        }
    }

    // MARK: 排程

    private func tick() {
        tickCount += 1
        let subs = allSubscriptions
        let anyVisible = screens.contains { $0.ready && $0.window.isVisible && $0.window.occlusionState.contains(.visible) }
        guard anyVisible, !subs.isEmpty else { wasActive = false; return }

        if !wasActive {             // 從「看不見」恢復：重設基準，避免第一筆數據是長時間平均
            stats.prime()
            wasActive = true
            return
        }
        if subs.contains("stats") { sendAll("stats", stats.fast()) }
        if subs.contains("procs"), tickCount % 3 == 0 { sendAll("procs", stats.procs()) }
        if subs.contains("slow"), tickCount % 30 == 0 { sendAll("slow", stats.slow()) }
    }

    private func filesChanged(_ paths: [String]) {
        var reloadPage = false, cssChanged = false
        for p in paths {
            let ext = (p as NSString).pathExtension.lowercased()
            if ext == "css" { cssChanged = true }
            else if ext == "js" || ext == "html" { reloadPage = true }
            else if p.hasSuffix("/layout.json") {
                if let d = try? Data(contentsOf: layoutURL), d != lastWrittenLayout { reloadPage = true }
            }
        }
        if reloadPage { reload() }
        else if cssChanged { sendAll("cssChanged", [:]) }
    }

    // MARK: 版面檔

    private func readLayout() -> Any {
        if let d = try? Data(contentsOf: layoutURL),
           let obj = try? JSONSerialization.jsonObject(with: d) as? [String: Any] {
            if let t = obj["theme"] as? String { currentTheme = t }
            return obj
        }
        return ["theme": "v4-monolith-zen", "widgets": [:], "positions": [:]]
    }

    private func writeLayout(_ obj: Any) -> Bool {
        guard JSONSerialization.isValidJSONObject(obj),
              let d = try? JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys]) else { return false }
        lastWrittenLayout = d
        if let t = (obj as? [String: Any])?["theme"] as? String { currentTheme = t }
        return (try? d.write(to: layoutURL, options: .atomic)) != nil
    }

    func listFiles(_ dir: String, ext: String) -> [String] {
        let url = root.appendingPathComponent(dir)
        let items = (try? FileManager.default.contentsOfDirectory(atPath: url.path)) ?? []
        return items.filter { $0.hasSuffix(".\(ext)") && !$0.hasPrefix("_") && !$0.hasPrefix(".") }
            .map { String($0.dropLast(ext.count + 1)) }
            .sorted()
    }

    // MARK: LoreForge 動態 port 探索（~/Library/Caches/LoreForge/ports.json）

    private static func readLorePorts() -> [String: Int] {
        let envCache = ProcessInfo.processInfo.environment["LOREFORGE_CACHE"]
        let cacheDir: URL
        if let envCache, !envCache.isEmpty {
            cacheDir = URL(fileURLWithPath: envCache, isDirectory: true)
        } else {
            cacheDir = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("LoreForge", isDirectory: true)
        }
        let url = cacheDir.appendingPathComponent("ports.json")
        guard let data = try? Data(contentsOf: url),
              let raw = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return [:]
        }
        var live: [String: Int] = [:]
        for (app, value) in raw {
            guard let entry = value as? [String: Any],
                  let portNum = entry["port"] as? NSNumber, CFGetTypeID(portNum) != CFBooleanGetTypeID(),
                  let pidNum = entry["pid"] as? NSNumber, CFGetTypeID(pidNum) != CFBooleanGetTypeID() else {
                continue
            }
            let port = portNum.intValue
            let pid = pidNum.intValue
            guard portNum.doubleValue == Double(port), port > 0, port <= 65535,
                  pidNum.doubleValue == Double(pid), pid > 0, pid <= Int(pid_t.max),
                  kill(pid_t(pid), 0) == 0 else {
                continue
            }
            live[app] = port
        }
        return live
    }

    // MARK: JS → Swift

    func userContentController(_ uc: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void) {
        guard let body = message.body as? [String: Any], let method = body["method"] as? String else {
            replyHandler(nil, "bad message"); return
        }
        let senderScreen = message.webView.flatMap { screen(for: $0) }
        let p = body["params"]
        let ps = p as? [String: Any] ?? [:]

        switch method {
        case "ready":
            senderScreen?.ready = true
            let frame = senderScreen?.window.frame ?? NSScreen.screens.first?.frame ?? .zero
            var payload: [String: Any] = [
                "layout": readLayout(),
                "themes": listFiles("themes", ext: "css"),
                "widgets": listFiles("widgets", ext: "js"),
                "info": stats.staticInfo(),
                "screen": ["w": frame.width, "h": frame.height, "id": senderScreen?.id ?? "primary", "count": screens.count],
                "uiState": sharedUIState,
            ]
            let gs = gitSummary.currentPayload()
            if !gs.isEmpty { payload["gitSummary"] = gs }
            replyHandler(payload, nil)
            onStateChange?()

        case "subscribe":
            senderScreen?.subscriptions = Set(p as? [String] ?? [])
            stats.prime()
            let subs = senderScreen?.subscriptions ?? []
            if let s = senderScreen {
                if subs.contains("disk") { send(s, "disk", stats.disk()) }
                if subs.contains("slow") { send(s, "slow", stats.slow()) }
                if subs.contains("procs") { send(s, "procs", stats.procs()) }
                if subs.contains("gitSummary") {
                    let gs = gitSummary.currentPayload()
                    if !gs.isEmpty { send(s, "gitSummary", gs) }
                    else { triggerGitSummary(force: false) }
                }
            }
            replyHandler(true, nil)

        case "saveLayout":
            let ok = writeLayout(p as Any)
            if ok {
                applySavedGitConfig()
                // 鏡像同步版面 / 主題 / 小工具設定到其他延伸螢幕
                sendAll("layoutUpdated", p as Any, except: senderScreen)
            }
            replyHandler(ok, nil)
            onStateChange?()

        case "syncState":
            // 純鏡像同步：把目前展開的側欄模組、分頁狀態同步到所有其他螢幕
            if let patch = p as? [String: Any] {
                for (k, v) in patch {
                    if v is NSNull { sharedUIState.removeValue(forKey: k) }
                    else { sharedUIState[k] = v }
                }
                sendAll("syncState", sharedUIState, except: senderScreen)
            }
            replyHandler(true, nil)

        case "setEditMode":
            let on = (p as? Bool) ?? false
            setEditMode(on, notifyJS: true, except: senderScreen)
            replyHandler(true, nil)

        case "focusWindow":
            // 使用者點擊輸入框時啟用鍵盤焦點，讓打字順暢
            NSApp.activate(ignoringOtherApps: true)
            senderScreen?.window.makeKey()
            replyHandler(true, nil)

        case "hitRegions":
            captureAll = ps["editing"] as? Bool ?? false
            let rects = (ps["rects"] as? [[Double]] ?? []).compactMap { r in
                r.count == 4 ? CGRect(x: r[0], y: r[1], width: r[2], height: r[3]) : nil
            }
            senderScreen?.hitRects = rects
            updatePassthrough()
            replyHandler(true, nil)

        case "refreshDisk":
            replyHandler(stats.disk(), nil)

        case "gitSummary":
            if let cfg = ps["config"] as? [String: Any] {
                gitSummary.updateConfig(cfg)
            }
            let force = ps["force"] as? Bool ?? false
            triggerGitSummary(force: force)
            let cur = gitSummary.currentPayload()
            replyHandler(cur.isEmpty ? ["loading": true] : cur, nil)

        case "pickFolders":
            NSApp.activate(ignoringOtherApps: true)
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = true
            panel.canChooseFiles = false
            panel.canChooseDirectories = true
            panel.directoryURL = URL(fileURLWithPath: NSHomeDirectory())
            panel.prompt = "加入掃描資料夾"
            let picked = panel.runModal() == .OK ? panel.urls.map(\.path) : []
            replyHandler(picked, nil)

        case "open":
            guard let target = p as? String else { replyHandler(false, nil); return }
            openTarget(target) { ok in
                replyHandler(ok, nil)
            }

        case "appIcon":
            replyHandler(Shell.iconDataURL(path: (p as? String) ?? "") ?? NSNull(), nil)

        case "pickApps":
            NSApp.activate(ignoringOtherApps: true)
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = true
            panel.canChooseDirectories = true
            panel.directoryURL = URL(fileURLWithPath: "/Applications")
            panel.prompt = "加入"
            let picked = panel.runModal() == .OK ? panel.urls : []
            replyHandler(picked.map { u in
                ["path": u.path, "name": FileManager.default.displayName(atPath: u.path)
                    .replacingOccurrences(of: ".app", with: "")]
            }, nil)

        case "notify":
            Shell.notify(title: ps["title"] as? String ?? "L-Deck",
                         body: ps["body"] as? String ?? "",
                         sound: ps["sound"] as? String)
            replyHandler(true, nil)

        case "access":
            let type: EKEntityType = (p as? String) == "reminders" ? .reminder : .event
            eventKit.requestAccess(type) { replyHandler($0, nil) }

        case "events":
            let s = Date(timeIntervalSince1970: (ps["start"] as? Double ?? 0) / 1000)
            let e = Date(timeIntervalSince1970: (ps["end"] as? Double ?? 0) / 1000)
            replyHandler(eventKit.events(start: s, end: e), nil)

        case "reminders":
            eventKit.reminders { replyHandler($0, nil) }

        case "setReminder":
            replyHandler(eventKit.setReminder(id: ps["id"] as? String ?? "",
                                              completed: ps["completed"] as? Bool ?? true), nil)

        case "addReminder":
            replyHandler(eventKit.addReminder(title: ps["title"] as? String ?? ""), nil)

        case "activateApp":
            replyHandler(ProcSampler.activate(appPath: ps["appPath"] as? String, pid: ps["pid"] as? Int), nil)

        case "showCalendar":
            let at = (ps["at"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) }
            let mode = (ps["view"] as? String) == "month" ? "month view" : "day view"
            Task.detached { Shell.showCalendar(at: at, view: mode) }
            replyHandler(true, nil)

        case "showReminders":
            NSWorkspace.shared.open(URL(fileURLWithPath: "/System/Applications/Reminders.app"))
            replyHandler(true, nil)

        case "activityMonitor":
            NSWorkspace.shared.open(URL(fileURLWithPath: "/System/Applications/Utilities/Activity Monitor.app"))
            replyHandler(true, nil)

        case "revealInFinder":
            if let path = p as? String { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)]) }
            replyHandler(true, nil)

        case "fetchNews":
            let keywords = ps["keywords"] as? [String] ?? []
            let lang = ps["lang"] as? String ?? "zh-TW"
            let limit = ps["limit"] as? Int ?? 8
            Task { @MainActor in
                var out: [[String: Any]] = []
                for k in keywords where !k.trimmingCharacters(in: .whitespaces).isEmpty {
                    out.append(["keyword": k, "items": await NewsFetcher.fetch(keyword: k, lang: lang, limit: limit)])
                }
                replyHandler(out, nil)
            }

        case "kbCards":
            let deckRoot = root
            let since = ps["since"] as? Int ?? -1
            Task.detached {
                let (version, cards) = KnowledgeCards.load(deckRoot: deckRoot)
                let reply: [String: Any] = cards == nil ? ["missing": true]
                    : version == since ? ["version": version, "unchanged": true]
                    : ["version": version, "cards": cards!]
                await MainActor.run { replyHandler(reply, nil) }
            }

        case "research", "chronProjects":
            let deckRoot = root
            Task { @MainActor in
                let combined = await Task.detached { ResearchCLI.loadCombined(cwd: KnowledgeCards.loreForgeRoot(from: deckRoot)) }.value
                replyHandler(combined ?? NSNull(), nil)
            }

        case "lorePorts":
            replyHandler(Self.readLorePorts(), nil)

        case "log":
            DeckLog.write(String(describing: p ?? ""))
            replyHandler(true, nil)

        default:
            replyHandler(nil, "unknown method: \(method)")
        }
    }

    // MARK: Navigation：外部連結交給系統開，不讓桌面頁面被導走

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        if let url = action.request.url, url.scheme != "deck", url.scheme != "about" {
            NSWorkspace.shared.open(url)
            decisionHandler(.cancel); return
        }
        decisionHandler(.allow)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if let s = screen(for: webView) {
            s.ready = false
            s.webView.reload()
        }
    }
}

// MARK: - 記錄檔：~/Library/Logs/NeonDeck.log（JS 錯誤也會寫進來）

enum DeckLog {
    static let url = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("Logs/NeonDeck.log")

    static func write(_ msg: String) {
        let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd HH:mm:ss"
        let line = "\(f.string(from: Date())) \(msg)\n"
        guard let data = line.data(using: .utf8) else { return }
        if let h = try? FileHandle(forWritingTo: url) {
            h.seekToEndOfFile(); h.write(data); try? h.close()
        } else {
            try? data.write(to: url)
        }
    }
}
