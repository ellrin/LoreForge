import Foundation
import CryptoKit

/// Git 近期提交 & LoreForge 程式改動摘要服務（雙類別）。
/// - 類別一（repos）：自動掃描指定根目錄下所有 Git 專案（含 LoreForge），彙整近期 commits 與 working tree 狀態。
/// - 類別二（lore）：專門針對 LoreForge 旗下程式模組（L-Paper / L-Brain / L-Deck / L-Slide / L-Reader / L-Echo / L-Shelf / commons）歸納改動。
/// - AI 中文濃縮：預設每 24 小時最多自動跑一次（且 commit 指紋沒變就完全不重跑），並支援使用者手動按更新立即觸發。
final class GitSummaryService {
    struct Config {
        var scanRoots: [String] = []        // 空陣列 = 自動使用 LoreForge 的父目錄（例如 ~）
        var maxRepos: Int = 10
        var days: Int = 14
        var refreshHours: Double = 24       // 預設一天掃一次，節省 AI 資源
        var aiProvider: String = "auto"     // auto | local | claude | agy | off
    }

    private struct CacheData: Codable {
        var fingerprint: String
        var lastAIAt: Double
        var provider: String
        var commitsBrief: String
        var loreBrief: String
        var repoNotes: [String: String]
        var loreModules: [String: String]
    }

    private let lock = NSLock()
    private var latestPayload: [String: Any] = [:]
    private var isRunning = false
    private var config = Config()

    private let deckRoot: URL
    private let cacheURL: URL

    init(deckRoot: URL) {
        self.deckRoot = deckRoot
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("NeonDeck", isDirectory: true)
        try? FileManager.default.createDirectory(at: caches, withIntermediateDirectories: true)
        self.cacheURL = caches.appendingPathComponent("git-summary-cache.json")
    }

    func updateConfig(_ dict: [String: Any]) {
        lock.lock(); defer { lock.unlock() }
        if let roots = dict["scanRoots"] as? [String] { config.scanRoots = roots }
        if let m = dict["maxRepos"] as? Int, m > 0 { config.maxRepos = min(30, m) }
        if let d = dict["days"] as? Int, d > 0 { config.days = min(90, d) }
        if let h = dict["refreshHours"] as? Double, h >= 0 { config.refreshHours = h }
        else if let h = dict["refreshHours"] as? Int, h >= 0 { config.refreshHours = Double(h) }
        if let p = dict["aiProvider"] as? String, !p.isEmpty { config.aiProvider = p }
    }

    func currentPayload() -> [String: Any] {
        lock.lock(); defer { lock.unlock() }
        return latestPayload
    }

    /// 掃描本地 Git 並在符合條件（或 force == true）時呼叫 AI 產生中文摘要。
    /// `onUpdate` 會呼叫 1~2 次：第一次先回傳最新 Git 原始資料（附既有快取 AI 摘要），若需重跑 AI 則完成後再推第二次。
    func refresh(force: Bool, onUpdate: @escaping @Sendable ([String: Any]) -> Void) {
        lock.lock()
        if isRunning { lock.unlock(); return }
        isRunning = true
        let cfg = config
        lock.unlock()

        Task.detached(priority: .utility) { [weak self] in
            guard let self else { return }
            defer { self.finishRunning() }

            let loreRoot = KnowledgeCards.loreForgeRoot(from: self.deckRoot)
            let roots = self.resolvedScanRoots(cfg: cfg, loreRoot: loreRoot)
            let repoURLs = self.discoverRepos(roots: roots, loreRoot: loreRoot)

            var repos: [[String: Any]] = []
            for url in repoURLs {
                if let info = self.inspectRepo(url: url, days: cfg.days) {
                    repos.append(info)
                }
            }
            repos.sort { ($0["lastCommitAt"] as? Double ?? 0) > ($1["lastCommitAt"] as? Double ?? 0) }
            if repos.count > cfg.maxRepos { repos = Array(repos.prefix(cfg.maxRepos)) }

            let loreData = loreRoot.map { self.inspectLoreModules(loreRoot: $0, days: cfg.days) } ?? [:]
            let fingerprint = self.computeFingerprint(repos: repos, lore: loreData)
            let cache = self.loadCache()
            let now = Date().timeIntervalSince1970

            // 判斷是否需要重跑 AI：
            // 1. aiProvider == "off" → 不跑
            // 2. force == true（使用者手動點更新）→ 立即重跑
            // 3. 自動觸發：refreshHours > 0 且 (無快取 或 指紋變動且距離上次 AI 超過 refreshHours)
            let hasCache = cache != nil
            let hoursSinceAI = cache.map { (now - $0.lastAIAt) / 3600.0 } ?? 9999
            let needsAI: Bool
            if cfg.aiProvider == "off" {
                needsAI = false
            } else if force {
                needsAI = !repos.isEmpty || !(loreData["modules"] as? [[String: Any]] ?? []).isEmpty
            } else if cfg.refreshHours <= 0 {
                needsAI = false // 設為 0 表示「僅手動」
            } else if !hasCache {
                needsAI = !repos.isEmpty
            } else if cache?.fingerprint == fingerprint {
                needsAI = false // 沒有新 commit，完全不浪費 AI
            } else {
                needsAI = hoursSinceAI >= cfg.refreshHours
            }

            let initialStatus: String
            if cfg.aiProvider == "off" { initialStatus = "off" }
            else if needsAI { initialStatus = "running" }
            else if cache?.fingerprint != fingerprint && hasCache { initialStatus = "cooldown" }
            else { initialStatus = hasCache ? "cached" : "idle" }

            let firstPayload = self.buildPayload(
                repos: repos,
                lore: loreData,
                cache: cache,
                aiStatus: initialStatus,
                aiError: nil,
                scanRoots: roots.map(\.path),
                scannedAt: now,
                refreshHours: cfg.refreshHours,
                staleChanges: cache != nil && cache?.fingerprint != fingerprint
            )
            self.storePayload(firstPayload)
            onUpdate(firstPayload)

            guard needsAI else { return }

            let (aiResult, aiErr) = await self.generateAISummary(repos: repos, lore: loreData, providerPref: cfg.aiProvider)
            let finalCache: CacheData?
            if let r = aiResult {
                let c = CacheData(
                    fingerprint: fingerprint,
                    lastAIAt: Date().timeIntervalSince1970,
                    provider: r.provider,
                    commitsBrief: r.commitsBrief,
                    loreBrief: r.loreBrief,
                    repoNotes: r.repoNotes,
                    loreModules: r.loreModules
                )
                self.saveCache(c)
                finalCache = c
            } else {
                finalCache = cache
            }

            let finalPayload = self.buildPayload(
                repos: repos,
                lore: loreData,
                cache: finalCache,
                aiStatus: aiResult != nil ? "ready" : "error",
                aiError: aiErr,
                scanRoots: roots.map(\.path),
                scannedAt: Date().timeIntervalSince1970,
                refreshHours: cfg.refreshHours,
                staleChanges: finalCache != nil && finalCache?.fingerprint != fingerprint
            )
            self.storePayload(finalPayload)
            onUpdate(finalPayload)
        }
    }

    private func finishRunning() {
        lock.lock(); isRunning = false; lock.unlock()
    }

    private func storePayload(_ p: [String: Any]) {
        lock.lock(); latestPayload = p; lock.unlock()
    }

    private func buildPayload(
        repos: [[String: Any]],
        lore: [String: Any],
        cache: CacheData?,
        aiStatus: String,
        aiError: String?,
        scanRoots: [String],
        scannedAt: Double,
        refreshHours: Double,
        staleChanges: Bool
    ) -> [String: Any] {
        var out: [String: Any] = [
            "repos": repos,
            "lore": lore,
            "scanRoots": scanRoots,
            "scannedAt": scannedAt * 1000,
            "aiStatus": aiStatus,
            "refreshHours": refreshHours,
            "staleChanges": staleChanges,
        ]
        if let err = aiError { out["aiError"] = err }
        if let c = cache {
            out["ai"] = [
                "provider": c.provider,
                "generatedAt": c.lastAIAt * 1000,
                "commitsBrief": c.commitsBrief,
                "loreBrief": c.loreBrief,
                "repoNotes": c.repoNotes,
                "loreModules": c.loreModules,
            ]
        }
        return out
    }

    // MARK: - Repo 自動探索

    private func resolvedScanRoots(cfg: Config, loreRoot: URL?) -> [URL] {
        if !cfg.scanRoots.isEmpty {
            return cfg.scanRoots
                .map { ($0 as NSString).expandingTildeInPath }
                .filter { FileManager.default.fileExists(atPath: $0) }
                .map { URL(fileURLWithPath: $0, isDirectory: true) }
        }
        if let lr = loreRoot {
            return [lr.deletingLastPathComponent()]
        }
        return [URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true)]
    }

    private static let skipDirNames: Set<String> = [
        "Library", "Applications", "Movies", "Music", "Pictures", "Downloads", "Public", "Desktop",
        "node_modules", "target", "build", "dist", "Pods", ".Trash", "LocalLLM", "private", "private-example",
        "venv", ".venv", "__pycache__", "DerivedData"
    ]

    private func discoverRepos(roots: [URL], loreRoot: URL?) -> [URL] {
        let fm = FileManager.default
        var found: [String: URL] = [:]

        if let lr = loreRoot, fm.fileExists(atPath: lr.appendingPathComponent(".git").path) {
            found[lr.standardizedFileURL.path] = lr.standardizedFileURL
        }

        func walk(_ dir: URL, depth: Int) {
            guard depth <= 2 else { return }
            let std = dir.standardizedFileURL
            if fm.fileExists(atPath: std.appendingPathComponent(".git").path) {
                found[std.path] = std
                return // 找到 git repo 就不再往下深入
            }
            guard depth < 2,
                  let entries = try? fm.contentsOfDirectory(
                    at: std,
                    includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey],
                    options: [.skipsHiddenFiles, .skipsPackageDescendants]
                  ) else { return }
            for entry in entries {
                let name = entry.lastPathComponent
                if Self.skipDirNames.contains(name) || name.hasPrefix(".") { continue }
                let rv = try? entry.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                if rv?.isSymbolicLink == true { continue }
                if rv?.isDirectory == true { walk(entry, depth: depth + 1) }
            }
        }

        for r in roots { walk(r, depth: 0) }
        return Array(found.values)
    }

    // MARK: - Git 讀取

    private func runGit(_ args: [String], cwd: URL) -> String? {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        p.arguments = args
        p.currentDirectoryURL = cwd
        var env = ProcessInfo.processInfo.environment
        env["GIT_OPTIONAL_LOCKS"] = "0"
        p.environment = env
        let out = Pipe()
        p.standardOutput = out
        p.standardError = Pipe()
        do {
            try p.run()
            let data = out.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            guard p.terminationStatus == 0 else { return nil }
            return String(data: data, encoding: .utf8)
        } catch {
            return nil
        }
    }

    private func inspectRepo(url: URL, days: Int) -> [String: Any]? {
        let branch = (runGit(["rev-parse", "--abbrev-ref", "HEAD"], cwd: url) ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !branch.isEmpty else { return nil }

        let statusOut = runGit(["status", "--porcelain"], cwd: url) ?? ""
        let dirtyLines = statusOut.split(separator: "\n").filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }

        let logOut = runGit(["log", "-n", "6", "--format=%H\u{1f}%h\u{1f}%ct\u{1f}%s"], cwd: url) ?? ""
        var commits: [[String: Any]] = []
        var lastAt: Double = 0
        let cutoff = Date().timeIntervalSince1970 - Double(days) * 86400
        var recentCount = 0

        for line in logOut.split(separator: "\n") {
            let parts = line.split(separator: "\u{1f}", omittingEmptySubsequences: false)
            guard parts.count >= 4 else { continue }
            let hash = String(parts[0])
            let short = String(parts[1])
            let ts = Double(parts[2]) ?? 0
            let msg = String(parts[3])
            if lastAt == 0 { lastAt = ts }
            if ts >= cutoff { recentCount += 1 }
            commits.append([
                "hash": hash,
                "short": short,
                "time": ts * 1000,
                "subject": msg,
            ])
        }
        guard !commits.isEmpty || !dirtyLines.isEmpty else { return nil }

        return [
            "name": url.lastPathComponent,
            "path": url.path,
            "branch": branch,
            "dirty": dirtyLines.count,
            "recentCount": recentCount,
            "lastCommitAt": lastAt * 1000,
            "commits": commits,
        ]
    }

    private func inspectLoreModules(loreRoot: URL, days: Int) -> [String: Any] {
        let logOut = runGit([
            "log", "-n", "30", "--since=\(days) days ago",
            "--name-only", "--format=COMMIT\u{1f}%H\u{1f}%h\u{1f}%ct\u{1f}%s"
        ], cwd: loreRoot) ?? ""

        struct ModBucket {
            var name: String
            var commitCount: Int = 0
            var lastAt: Double = 0
            var subjects: [String] = []
            var dirtyFiles: Int = 0
        }

        var buckets: [String: ModBucket] = [:]
        var curSubject = ""
        var curTs: Double = 0
        var curTouched = Set<String>()

        func flush() {
            guard !curSubject.isEmpty else { return }
            for mod in curTouched {
                var b = buckets[mod] ?? ModBucket(name: mod)
                b.commitCount += 1
                if curTs > b.lastAt { b.lastAt = curTs }
                if b.subjects.count < 5 && !b.subjects.contains(curSubject) {
                    b.subjects.append(curSubject)
                }
                buckets[mod] = b
            }
            curTouched.removeAll()
        }

        for rawLine in logOut.split(separator: "\n", omittingEmptySubsequences: false) {
            let line = String(rawLine).trimmingCharacters(in: .whitespacesAndNewlines)
            if line.hasPrefix("COMMIT\u{1f}") {
                flush()
                let parts = line.split(separator: "\u{1f}", omittingEmptySubsequences: false)
                if parts.count >= 5 {
                    curTs = Double(parts[3]) ?? 0
                    curSubject = String(parts[4])
                }
            } else if !line.isEmpty {
                let top = Self.loreModuleName(for: line)
                curTouched.insert(top)
            }
        }
        flush()

        // Working tree 變動歸類到模組
        let statusOut = runGit(["status", "--porcelain"], cwd: loreRoot) ?? ""
        var totalDirty = 0
        for rawLine in statusOut.split(separator: "\n") {
            let s = String(rawLine)
            guard s.count > 3 else { continue }
            totalDirty += 1
            let filePath = String(s.dropFirst(3)).trimmingCharacters(in: .whitespaces)
            let mod = Self.loreModuleName(for: filePath)
            var b = buckets[mod] ?? ModBucket(name: mod)
            b.dirtyFiles += 1
            buckets[mod] = b
        }

        let modules: [[String: Any]] = buckets.values
            .sorted { a, b in
                if a.dirtyFiles != b.dirtyFiles { return a.dirtyFiles > b.dirtyFiles }
                if a.lastAt != b.lastAt { return a.lastAt > b.lastAt }
                return a.commitCount > b.commitCount
            }
            .map { b in
                [
                    "name": b.name,
                    "commits": b.commitCount,
                    "dirty": b.dirtyFiles,
                    "lastAt": b.lastAt * 1000,
                    "subjects": b.subjects,
                ]
            }

        return [
            "path": loreRoot.path,
            "dirtyTotal": totalDirty,
            "modules": modules,
        ]
    }

    private static func loreModuleName(for relPath: String) -> String {
        let first = relPath.split(separator: "/").first.map(String.init) ?? "root"
        if first.hasPrefix("L-") || first == "commons" || first == "docs" || first == "scripts" {
            return first
        }
        return "LoreForge"
    }

    // MARK: - Fingerprint & Disk Cache

    private func computeFingerprint(repos: [[String: Any]], lore: [String: Any]) -> String {
        var acc = ""
        for r in repos {
            let name = r["name"] as? String ?? ""
            let dirty = r["dirty"] as? Int ?? 0
            let head = ((r["commits"] as? [[String: Any]])?.first?["hash"] as? String) ?? ""
            acc += "\(name):\(head):\(dirty)|"
        }
        if let mods = lore["modules"] as? [[String: Any]] {
            for m in mods {
                acc += "L:\(m["name"] as? String ?? ""):\(m["commits"] as? Int ?? 0):\(m["dirty"] as? Int ?? 0)|"
            }
        }
        let digest = SHA256.hash(data: Data(acc.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    private func loadCache() -> CacheData? {
        guard let d = try? Data(contentsOf: cacheURL) else { return nil }
        return try? JSONDecoder().decode(CacheData.self, from: d)
    }

    private func saveCache(_ c: CacheData) {
        if let d = try? JSONEncoder().encode(c) {
            try? d.write(to: cacheURL, options: .atomic)
        }
    }

    // MARK: - AI 中文重點摘要（共用本地 llama-server → claude CLI → agy CLI）

    private struct AIResult {
        var provider: String
        var commitsBrief: String
        var loreBrief: String
        var repoNotes: [String: String]
        var loreModules: [String: String]
    }

    private func buildPrompt(repos: [[String: Any]], lore: [String: Any]) -> String {
        var lines: [String] = [
            "你是使用者的開發進度小幫手。請根據以下兩類 Git 紀錄，用簡潔精準的「繁體中文」產出 JSON 摘要（只輸出純 JSON，不要 markdown 圍欄或任何多餘文字）。",
            "JSON 格式：",
            #"{"commitsBrief":"1~2句總結最近跨專案整體進度","repoNotes":{"專案名":"15~30字精煉重點"},"loreBrief":"1~2句總結最近對LoreForge程式的主要改動","loreModules":{"模組名":"15~35字改動摘要"}}"#,
            "",
            "=== 類別一：近期跨專案 Git Commits ==="
        ]
        for r in repos.prefix(8) {
            let name = r["name"] as? String ?? ""
            let branch = r["branch"] as? String ?? ""
            let dirty = r["dirty"] as? Int ?? 0
            lines.append("[\(name)] branch=\(branch) uncommitted=\(dirty)")
            for c in (r["commits"] as? [[String: Any]] ?? []).prefix(4) {
                let s = String((c["subject"] as? String ?? "").prefix(140))
                lines.append("  - \(s)")
            }
        }
        lines.append("")
        lines.append("=== 類別二：LoreForge 程式模組改動 ===")
        for m in (lore["modules"] as? [[String: Any]] ?? []).prefix(8) {
            let name = m["name"] as? String ?? ""
            let cnt = m["commits"] as? Int ?? 0
            let dirty = m["dirty"] as? Int ?? 0
            lines.append("[\(name)] commits=\(cnt) uncommitted=\(dirty)")
            for s in (m["subjects"] as? [String] ?? []).prefix(4) {
                lines.append("  - \(String(s.prefix(140)))")
            }
        }
        return lines.joined(separator: "\n")
    }

    private func generateAISummary(repos: [[String: Any]], lore: [String: Any], providerPref: String) async -> (AIResult?, String?) {
        let prompt = buildPrompt(repos: repos, lore: lore)
        let order: [String]
        switch providerPref {
        case "local": order = ["local"]
        case "claude": order = ["claude"]
        case "agy": order = ["agy"]
        default: order = ["local", "claude", "agy"]
        }

        var errors: [String] = []
        for p in order {
            switch p {
            case "local":
                if let (text, label) = await callSharedLocalLLM(prompt: prompt) {
                    if let parsed = parseAIJSON(text, provider: label) { return (parsed, nil) }
                    errors.append("local: JSON 解析失敗")
                } else if providerPref == "local" {
                    errors.append("本地模型未啟動（local-model.json 無運作中伺服器）")
                }
            case "claude":
                if let text = callClaudeCLI(prompt: prompt) {
                    if let parsed = parseAIJSON(text, provider: "claude") { return (parsed, nil) }
                    errors.append("claude: JSON 解析失敗")
                } else if providerPref == "claude" {
                    errors.append("claude CLI 無法呼叫")
                }
            case "agy":
                if let text = callAgyCLI(prompt: prompt) {
                    if let parsed = parseAIJSON(text, provider: "agy") { return (parsed, nil) }
                    errors.append("agy: JSON 解析失敗")
                } else if providerPref == "agy" {
                    errors.append("agy CLI 無法呼叫")
                }
            default:
                break
            }
        }
        return (nil, errors.isEmpty ? "找不到可用的本地模型或 AI CLI（local / claude / agy）" : errors.joined(separator: "；"))
    }

    /// 讀取 LoreForge 共用的 `<cache>/LoreForge/local-model.json`，若本地 llama-server 正在執行就直接呼叫。
    private func callSharedLocalLLM(prompt: String) async -> (String, String)? {
        let cacheBase = ProcessInfo.processInfo.environment["LOREFORGE_CACHE"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("LoreForge")
        let regURL = cacheBase.appendingPathComponent("local-model.json")
        guard let data = try? Data(contentsOf: regURL),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let srv = json["server"] as? [String: Any],
              let baseURL = srv["url"] as? String, !baseURL.isEmpty,
              (srv["loading"] as? Bool) != true,
              let endpoint = URL(string: baseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + "/chat/completions")
        else { return nil }

        let modelName = srv["model"] as? String ?? "local"
        var req = URLRequest(url: endpoint)
        req.httpMethod = "POST"
        req.timeoutInterval = 45
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body: [String: Any] = [
            "model": modelName,
            "temperature": 0.2,
            "max_tokens": 700,
            "messages": [
                ["role": "system", "content": "只輸出合法的單一 JSON 物件，使用繁體中文，不要加 markdown 標記。"],
                ["role": "user", "content": prompt]
            ]
        ]
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)

        guard let (respData, resp) = try? await URLSession.shared.data(for: req),
              let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
              let obj = try? JSONSerialization.jsonObject(with: respData) as? [String: Any],
              let choices = obj["choices"] as? [[String: Any]],
              let msg = choices.first?["message"] as? [String: Any],
              let content = msg["content"] as? String, !content.isEmpty
        else { return nil }
        return (content, "local:\(modelName)")
    }

    private func findBinary(_ name: String) -> String? {
        let home = NSHomeDirectory()
        let candidates = [
            "\(home)/.local/bin/\(name)",
            "/opt/homebrew/bin/\(name)",
            "/usr/local/bin/\(name)",
            "/usr/bin/\(name)"
        ]
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0) }
    }

    private func runCLI(path: String, args: [String], timeoutSec: Double = 60) -> String? {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: path)
        p.arguments = args
        let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent("ldeck-ai-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        p.currentDirectoryURL = tmpDir

        var env = ProcessInfo.processInfo.environment
        env.removeValue(forKey: "CLAUDECODE")
        let home = NSHomeDirectory()
        env["PATH"] = "\(home)/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
        p.environment = env

        let out = Pipe()
        p.standardInput = FileHandle.nullDevice
        p.standardOutput = out
        p.standardError = Pipe()

        do {
            try p.run()
        } catch {
            return nil
        }

        let sema = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .utility).async {
            p.waitUntilExit()
            sema.signal()
        }
        if sema.wait(timeout: .now() + timeoutSec) == .timedOut {
            p.terminate()
            return nil
        }
        guard p.terminationStatus == 0 else { return nil }
        let data = out.fileHandleForReading.readDataToEndOfFile()
        return String(data: data, encoding: .utf8)
    }

    private func callClaudeCLI(prompt: String) -> String? {
        guard let bin = findBinary("claude") else { return nil }
        guard let raw = runCLI(path: bin, args: [
            "-p", prompt,
            "--output-format", "json",
            "--no-session-persistence",
            "--model", "haiku"
        ], timeoutSec: 45) else { return nil }
        if let d = raw.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
           let res = obj["result"] as? String {
            return res
        }
        return raw
    }

    private func callAgyCLI(prompt: String) -> String? {
        guard let bin = findBinary("agy") else { return nil }
        guard let raw = runCLI(path: bin, args: [
            "-p=\(prompt)",
            "--output-format", "json",
            "--disable-slash-commands",
            "--mode", "plan"
        ], timeoutSec: 60) else { return nil }
        if let d = raw.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
           let res = obj["response"] as? String {
            return res
        }
        return raw
    }

    private func parseAIJSON(_ raw: String, provider: String) -> AIResult? {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if let start = s.firstIndex(of: "{"), let end = s.lastIndex(of: "}") {
            s = String(s[start...end])
        }
        guard let d = s.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return nil }
        let commitsBrief = obj["commitsBrief"] as? String ?? ""
        let loreBrief = obj["loreBrief"] as? String ?? ""
        let repoNotes = obj["repoNotes"] as? [String: String] ?? [:]
        let loreModules = obj["loreModules"] as? [String: String] ?? [:]
        guard !commitsBrief.isEmpty || !loreBrief.isEmpty || !repoNotes.isEmpty || !loreModules.isEmpty else { return nil }
        return AIResult(
            provider: provider,
            commitsBrief: commitsBrief,
            loreBrief: loreBrief,
            repoNotes: repoNotes,
            loreModules: loreModules
        )
    }
}
