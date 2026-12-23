//
// DevReaper 菜单栏应用启动器（Swift + AppKit + WebKit）
//
// 形态对齐本机 ssd-health：
//   * LSUIElement=1，无 Dock 图标，常驻菜单栏托盘
//   * 主窗口内嵌 DevReaper 现有 Web 控制台（WKWebView），不使用系统浏览器
//   * 关闭窗口只隐藏，托盘继续驻留；点托盘「显示主窗口」重新打开
//   * 托盘「退出」或 Cmd+Q 才真正结束，并停止内置的本地服务进程
//
// 构建：见 scripts/build-macos-app.sh
//

import Cocoa
import WebKit

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, WKNavigationDelegate {
    private var window: NSWindow!
    private var webView: WKWebView?
    private var loadingLabel: NSTextField!
    private var statusItem: NSStatusItem!

    private var task: Process?
    private var pipe: Pipe?
    private var rawBuffer = Data()
    private var lastLines: [String] = []
    private var consoleURL: URL?
    private var quitting = false

    // MARK: - 生命周期

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        installMainMenu()
        buildStatusItem()
        buildWindow()
        showMainWindow()
        startServer()
    }

    /// 托盘/无 Dock 图标应用也需要主菜单，窗口在前台时 ⌘Q 才能直接退出。
    private func installMainMenu() {
        let mainMenu = NSMenu()
        let appItem = NSMenuItem()
        mainMenu.addItem(appItem)
        let appMenu = NSMenu()
        let quitItem = NSMenuItem(
            title: "退出 DevReaper",
            action: #selector(NSApplication.terminate(_:)),
            keyEquivalent: "q"
        )
        quitItem.target = NSApp
        appMenu.addItem(quitItem)
        appItem.submenu = appMenu
        NSApp.mainMenu = mainMenu
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showMainWindow()
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        stopServer()
    }

    // MARK: - 窗口

    private func buildWindow() {
        let rect = NSRect(x: 0, y: 0, width: 1120, height: 760)
        window = NSWindow(
            contentRect: rect,
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "DevReaper"
        window.minSize = NSSize(width: 900, height: 600)
        window.delegate = self
        window.center()
        window.setFrameAutosaveName("DevReaperMainWindow")

        let container = NSView(frame: rect)
        window.contentView = container

        loadingLabel = NSTextField(labelWithString: "正在启动本机控制台…")
        loadingLabel.font = .systemFont(ofSize: 15)
        loadingLabel.textColor = .secondaryLabelColor
        loadingLabel.alignment = .center
        loadingLabel.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(loadingLabel)
        NSLayoutConstraint.activate([
            loadingLabel.centerXAnchor.constraint(equalTo: container.centerXAnchor),
            loadingLabel.centerYAnchor.constraint(equalTo: container.centerYAnchor),
        ])
    }

    @objc private func showMainWindowAction() {
        showMainWindow()
    }

    private func showMainWindow() {
        guard let window else { return }
        // 托盘应用从任意桌面空间唤起时，让窗口跟随到当前活动空间并强制置前。
        window.collectionBehavior = [.managed, .moveToActiveSpace]
        window.orderFrontRegardless()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc private func reloadPageAction() {
        webView?.isHidden = false
        loadingLabel.isHidden = true
        webView?.reload()
        showMainWindow()
    }

    // 关闭窗口只隐藏，托盘继续驻留。
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        sender.orderOut(nil)
        return false
    }

    private func installWebView(_ url: URL) {
        if let webView {
            webView.isHidden = false
            loadingLabel.isHidden = true
            webView.load(URLRequest(url: url))
            return
        }

        let config = WKWebViewConfiguration()
        config.websiteDataStore = .default()
        let view = WKWebView(frame: window.contentView?.bounds ?? .zero, configuration: config)
        view.autoresizingMask = [.width, .height]
        view.navigationDelegate = self
        window.contentView?.addSubview(view)
        webView = view

        loadingLabel.isHidden = true
        view.load(URLRequest(url: url))
    }

    private func fail(_ message: String) {
        loadingLabel.isHidden = false
        loadingLabel.textColor = .systemRed
        loadingLabel.stringValue = message
        webView?.isHidden = true
        showMainWindow()
    }

    // MARK: - 菜单栏托盘

    private func buildStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let button = statusItem.button {
            button.image = NSImage(
                systemSymbolName: "internaldrive",
                accessibilityDescription: "DevReaper"
            )
            button.image?.isTemplate = true
            button.toolTip = "DevReaper"
        }

        let menu = NSMenu()
        let showItem = NSMenuItem(
            title: "显示主窗口",
            action: #selector(showMainWindowAction),
            keyEquivalent: ""
        )
        showItem.target = self
        menu.addItem(showItem)

        let reloadItem = NSMenuItem(
            title: "重新加载页面",
            action: #selector(reloadPageAction),
            keyEquivalent: "r"
        )
        reloadItem.target = self
        menu.addItem(reloadItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(
            title: "退出 DevReaper",
            action: #selector(NSApplication.terminate(_:)),
            keyEquivalent: "q"
        )
        quitItem.target = NSApp
        menu.addItem(quitItem)

        statusItem.menu = menu
    }

    // MARK: - 内置本地服务

    private func startServer() {
        guard let resources = Bundle.main.resourceURL else {
            fail("应用资源目录缺失。")
            return
        }
        let binary = resources.appendingPathComponent("devreaper")
        guard FileManager.default.isExecutableFile(atPath: binary.path) else {
            fail("未找到内置的 devreaper 可执行文件。")
            return
        }

        let process = Process()
        process.executableURL = binary
        process.arguments = ["ui", "--no-open"]
        process.currentDirectoryURL = FileManager.default.homeDirectoryForCurrentUser

        // Finder / launchd 启动时 PATH 很精简；补上常见用户目录，保证控制台里
        // 托管的子任务仍能找到 python3 / npm 等工具。
        var env = ProcessInfo.processInfo.environment
        let basePath = env["PATH"] ?? "/usr/bin:/bin:/usr/sbin:/sbin"
        env["PATH"] = "\(NSHomeDirectory())/.local/bin:/opt/homebrew/bin:/usr/local/bin:\(basePath)"
        process.environment = env

        let outPipe = Pipe()
        process.standardOutput = outPipe
        process.standardError = outPipe
        pipe = outPipe
        task = process

        outPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            // availableData 立即返回当前可用字节（EOF 时为空）。不能用
            // read(upToCount:) 的阻塞语义等凑满缓冲，否则启动横幅里的 URL 永远取不到。
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                return
            }
            DispatchQueue.main.async {
                self?.consume(data)
            }
        }

        process.terminationHandler = { [weak self] proc in
            DispatchQueue.main.async {
                guard let self else { return }
                self.pipe?.fileHandleForReading.readabilityHandler = nil
                if let rest = self.pipe?.fileHandleForReading.availableData, !rest.isEmpty {
                    self.consume(rest)
                }
                if self.quitting { return }
                if self.consoleURL != nil && proc.terminationStatus == 0 {
                    // 复用了已在运行的实例，本进程正常退出。
                    return
                }
                if self.consoleURL == nil {
                    let hint = self.errorHint()
                    self.fail("启动失败（退出码 \(proc.terminationStatus)）" + hint)
                }
            }
        }

        do {
            try process.run()
        } catch {
            fail("无法启动控制台：\(error.localizedDescription)")
        }
    }

    private func stopServer() {
        guard !quitting else { return }
        quitting = true
        pipe?.fileHandleForReading.readabilityHandler = nil

        guard let process = task, process.isRunning else { return }
        process.terminate()
        for _ in 0..<20 where process.isRunning {
            usleep(50_000) // 约 1 秒
        }
        if process.isRunning {
            kill(process.processIdentifier, SIGKILL)
        }
    }

    // MARK: - 输出解析

    private func consume(_ data: Data) {
        // 先按原始字节累积，再按 \n 切行；多字节 UTF-8 被读边界截断时只处理完整行，
        // 残留字节留到下次，避免整块丢弃导致 URL 丢失。
        rawBuffer.append(data)

        while let newline = rawBuffer.firstIndex(of: 0x0A) {
            let lineData = rawBuffer.subdata(in: rawBuffer.startIndex..<newline)
            rawBuffer.removeSubrange(rawBuffer.startIndex...newline)

            let line = String(data: lineData, encoding: .utf8)
                ?? String(data: lineData, encoding: .isoLatin1)
                ?? ""
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                lastLines.append(trimmed)
                if lastLines.count > 6 {
                    lastLines.removeFirst(lastLines.count - 6)
                }
            }
            if consoleURL == nil, let url = extractURL(from: line) {
                consoleURL = url
                installWebView(url)
            }
        }
    }

    private func errorHint() -> String {
        let tail = lastLines.suffix(2).joined(separator: " · ")
        guard !tail.isEmpty else { return "" }
        let clipped = tail.count > 160 ? String(tail.suffix(160)) : tail
        return "\n\(clipped)"
    }

    private func extractURL(from line: String) -> URL? {
        let separators: Set<Character> = [" ", "\t", "\r", "\n"]
        for token in line.split(whereSeparator: { separators.contains($0) }) {
            let text = String(token)
            if text.hasPrefix("http://127.0.0.1") {
                return URL(string: text)
            }
        }
        return nil
    }

    // MARK: - WKNavigationDelegate

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        // 页面开始渲染后恢复显示（修复失败后重载仍隐藏的问题）
        webView.isHidden = false
        loadingLabel.isHidden = true
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.isHidden = false
        loadingLabel.isHidden = true
    }

    func webView(
        _ webView: WKWebView,
        didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: Error
    ) {
        // 取消导航（如重载打断上一次加载）不算失败
        if let urlError = error as? URLError, urlError.code == .cancelled {
            return
        }
        fail("页面加载失败：\(error.localizedDescription)" + errorHint())
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.run()
