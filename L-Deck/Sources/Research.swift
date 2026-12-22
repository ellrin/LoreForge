import Darwin
import Foundation

/// 研究進度：跑安裝好的 `lorechron-cli research`（路徑見 scripts/install-chron-schedule.sh，只讀）。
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
}
