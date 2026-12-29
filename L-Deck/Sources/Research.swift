import Darwin
import Foundation

/// 研究與一般專案進度：
/// - 研究專案：跑安裝好的 `lorechron-cli research`（路徑見 scripts/install-chron-schedule.sh，只讀）。
/// - 一般 L-Chron 專案：直接唯讀掃描 `private/LoreChron/projects/`（`project.toml`、`milestones.json`、
///   `entries/YYYY/MM.jsonl`、`bindings.json`），不寫檔、不建資料夾。
enum ResearchCLI {
    /// 印出的 JSON；沒有執行檔、失敗或超過 10 秒 → nil。`cwd`＝LoreForge（讓它找得到資料夾）。
    static func run(cwd: URL?) -> Data? {
        let p = Process()
        p.executableURL = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/LoreChron/bin/lorechron-cli")
        p.arguments = ["research"]
        if let cwd { p.currentDirectoryURL = cwd }
        let out = Pipe()
        p.standardInput = FileHandle.nullDevice
        p.standardOutput = out
        p.standardError = FileHandle.nullDevice
        do { try p.run() } catch { return nil }
        let pid = p.processIdentifier
        let timeout = DispatchWorkItem { kill(pid, SIGKILL) }
        DispatchQueue.global().asyncAfter(deadline: .now() + 10, execute: timeout)
        let data = out.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        timeout.cancel()
        return p.terminationStatus == 0 ? data : nil
    }

    /// 合併回傳 `{ "research": [...], "projects": [...] }`：
    /// 保留原有 `research` 陣列完全相容，同時提供全部進行中 L-Chron 專案與最新進度。
    static func loadCombined(cwd: URL?) -> [String: Any]? {
        var researchList: [[String: Any]] = []
        if let data = run(cwd: cwd),
           let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
           let list = obj["research"] as? [[String: Any]] {
            researchList = list
        }
        let projects = ChronProjectsLoader.load(cwd: cwd)
        if researchList.isEmpty && projects.isEmpty {
            return ["research": [], "projects": []]
        }
        return ["research": researchList, "projects": projects]
    }
}

/// 唯讀載入全部 L-Chron 進行中專案（含一般專案與研究專案、最新進度條目與綁定數）。
enum ChronProjectsLoader {
    static func chronDir(cwd: URL?) -> URL? {
        let env = ProcessInfo.processInfo.environment
        if let d = env["LORECHRON_DATA"], !d.isEmpty {
            return URL(fileURLWithPath: d, isDirectory: true)
        }
        if let p = env["LOREFORGE_PRIVATE"], !p.isEmpty {
            return URL(fileURLWithPath: p, isDirectory: true).appendingPathComponent("LoreChron", isDirectory: true)
        }
        return cwd?.appendingPathComponent("private/LoreChron", isDirectory: true)
    }

    static func load(cwd: URL?) -> [[String: Any]] {
        guard let root = chronDir(cwd: cwd) else { return [] }
        let projectsDir = root.appendingPathComponent("projects", isDirectory: true)
        let fm = FileManager.default
        guard let dirs = try? fm.contentsOfDirectory(at: projectsDir, includingPropertiesForKeys: [.isDirectoryKey], options: [.skipsHiddenFiles]) else {
            return []
        }

        struct Row {
            let order: Int
            let created: String
            let id: String
            let dict: [String: Any]
        }

        var rows: [Row] = []
        for dir in dirs {
            let tomlURL = dir.appendingPathComponent("project.toml")
            guard let raw = try? String(contentsOf: tomlURL, encoding: .utf8) else { continue }
            let meta = parseProjectToml(raw, fallbackId: dir.lastPathComponent)
            if meta.archived { continue }

            let isResearch = meta.tags.contains("kind:research")
            let pct = milestoneProgressPct(in: dir)
            let latest = latestEntry(in: dir)
            let (boundRepos, boundApps) = bindingCounts(in: dir)
            let encoded = meta.id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? meta.id
            let url = isResearch ? "lore-ch://research/\(encoded)" : "lore-ch://project/\(encoded)"

            var item: [String: Any] = [
                "id": meta.id,
                "name": meta.name,
                "description": meta.description,
                "tags": meta.tags,
                "isResearch": isResearch,
                "pct": pct,
                "boundRepos": boundRepos,
                "boundApps": boundApps,
                "url": url,
            ]
            if let latest {
                item["latestDate"] = latest.date
                item["latestText"] = latest.text
            }
            rows.append(Row(order: meta.order, created: meta.created, id: meta.id, dict: item))
        }

        rows.sort {
            if $0.order != $1.order { return $0.order < $1.order }
            if $0.created != $1.created { return $0.created < $1.created }
            return $0.id < $1.id
        }
        return rows.map(\.dict)
    }

    private struct ProjectMeta {
        var id: String
        var name: String
        var description: String
        var tags: [String]
        var created: String
        var archived: Bool
        var order: Int
    }

    private static func parseProjectToml(_ raw: String, fallbackId: String) -> ProjectMeta {
        var meta = ProjectMeta(id: fallbackId, name: fallbackId, description: "", tags: [], created: "", archived: false, order: 0)
        for line in raw.components(separatedBy: .newlines) {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty || trimmed.hasPrefix("#") || trimmed.hasPrefix("[") {
                if trimmed.hasPrefix("[") { break } // stop before nested TOML tables
                continue
            }
            guard let eq = trimmed.firstIndex(of: "=") else { continue }
            let key = trimmed[..<eq].trimmingCharacters(in: .whitespaces)
            let val = trimmed[trimmed.index(after: eq)...].trimmingCharacters(in: .whitespaces)
            switch key {
            case "id": meta.id = unquote(val)
            case "name": meta.name = unquote(val)
            case "description": meta.description = unquote(val)
            case "created": meta.created = unquote(val)
            case "archived": meta.archived = (val == "true")
            case "order": meta.order = Int(val) ?? 0
            case "tags": meta.tags = parseStringArray(val)
            default: break
            }
        }
        return meta
    }

    private static func unquote(_ s: String) -> String {
        var t = s.trimmingCharacters(in: .whitespaces)
        if t.hasPrefix("\"") && t.hasSuffix("\"") && t.count >= 2 {
            t = String(t.dropFirst().dropLast())
            return t.replacingOccurrences(of: "\\\"", with: "\"")
                .replacingOccurrences(of: "\\n", with: " ")
                .replacingOccurrences(of: "\\\\", with: "\\")
        }
        if t.hasPrefix("'") && t.hasSuffix("'") && t.count >= 2 {
            return String(t.dropFirst().dropLast())
        }
        return t
    }

    private static func parseStringArray(_ val: String) -> [String] {
        guard let l = val.firstIndex(of: "["), let r = val.lastIndex(of: "]"), l < r else { return [] }
        let inner = val[val.index(after: l)..<r]
        return inner.split(separator: ",").map { unquote(String($0)) }.filter { !$0.isEmpty }
    }

    private static func milestoneProgressPct(in projectDir: URL) -> Double {
        let url = projectDir.appendingPathComponent("milestones.json")
        guard let data = try? Data(contentsOf: url),
              let raw = try? JSONSerialization.jsonObject(with: data) else { return 0 }
        let items: [[String: Any]]
        if let arr = raw as? [[String: Any]] {
            items = arr
        } else if let obj = raw as? [String: Any], let arr = obj["milestones"] as? [[String: Any]] {
            items = arr
        } else {
            return 0
        }
        guard !items.isEmpty else { return 0 }
        var total = 0.0
        for m in items {
            if let prog = m["progress"] as? [String: Any] {
                if let pct = prog["pct"] as? Double {
                    total += max(0, min(100, pct))
                } else if let checks = prog["items"] as? [[String: Any]], !checks.isEmpty {
                    let done = checks.filter { ($0["done"] as? Bool) == true }.count
                    total += 100.0 * Double(done) / Double(checks.count)
                }
            }
        }
        return (total / Double(items.count)).rounded()
    }

    private static func latestEntry(in projectDir: URL) -> (date: String, text: String)? {
        let entriesDir = projectDir.appendingPathComponent("entries", isDirectory: true)
        let fm = FileManager.default
        guard let years = try? fm.contentsOfDirectory(at: entriesDir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]) else {
            return nil
        }
        for yDir in years.sorted(by: { $0.lastPathComponent > $1.lastPathComponent }) {
            guard let months = try? fm.contentsOfDirectory(at: yDir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]) else {
                continue
            }
            for mFile in months.filter({ $0.pathExtension == "jsonl" }).sorted(by: { $0.lastPathComponent > $1.lastPathComponent }) {
                guard let content = try? String(contentsOf: mFile, encoding: .utf8) else { continue }
                let lines = content.components(separatedBy: .newlines).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
                for line in lines.reversed() {
                    if let d = line.data(using: .utf8),
                       let obj = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any],
                       let date = obj["date"] as? String,
                       let text = obj["text"] as? String,
                       !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        let snippet = text.replacingOccurrences(of: "\n", with: " ").trimmingCharacters(in: .whitespaces)
                        let short = snippet.count > 120 ? String(snippet.prefix(120)) + "…" : snippet
                        return (date, short)
                    }
                }
            }
        }
        return nil
    }

    private static func bindingCounts(in projectDir: URL) -> (Int, Int) {
        let url = projectDir.appendingPathComponent("bindings.json")
        guard let data = try? Data(contentsOf: url),
              let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            return (0, 0)
        }
        let repos = (obj["repos"] as? [Any])?.count ?? 0
        let apps = (obj["apps"] as? [Any])?.count ?? 0
        return (repos, apps)
    }
}
