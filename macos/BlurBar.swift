import AppKit
import QuartzCore

enum BlurMode: String, CaseIterable, Codable {
    case tint, frost, acrylic, smoked, ice, warm

    var title: String {
        switch self {
        case .tint: return "Tint"
        case .frost: return "Frost"
        case .acrylic: return "Acrylic"
        case .smoked: return "Smoked"
        case .ice: return "Ice"
        case .warm: return "Warm"
        }
    }

    var material: NSVisualEffectView.Material {
        switch self {
        case .tint: return .hudWindow
        case .frost: return .underWindowBackground
        case .acrylic: return .popover
        case .smoked: return .hudWindow
        case .ice: return .sheet
        case .warm: return .sidebar
        }
    }

    func tintColor(intensity: CGFloat) -> NSColor {
        let t = max(0, min(1, intensity))
        switch self {
        case .tint: return NSColor(calibratedWhite: 0, alpha: 0.10 + t * 0.90)
        case .frost: return NSColor(calibratedRed: 0.88, green: 0.92, blue: 0.97, alpha: t * 0.22)
        case .acrylic: return NSColor(calibratedRed: 0.06, green: 0.07, blue: 0.09, alpha: t * 0.56)
        case .smoked: return NSColor(calibratedRed: 0.03, green: 0.04, blue: 0.05, alpha: t * 0.86)
        case .ice: return NSColor(calibratedRed: 0.93, green: 0.95, blue: 0.99, alpha: t * 0.72)
        case .warm: return NSColor(calibratedRed: 0.27, green: 0.13, blue: 0.02, alpha: t * 0.68)
        }
    }
}

enum ScreenSide: String, CaseIterable, Codable {
    case left, right, top, bottom
    var isHorizontal: Bool { self == .top || self == .bottom }
    var title: String {
        switch self {
        case .left: return "Left to Right"
        case .right: return "Right to Left"
        case .top: return "Top to Bottom"
        case .bottom: return "Bottom to Top"
        }
    }
}

struct AppConfig: Codable {
    var enabled: Bool = true
    var mode: BlurMode = .frost
    var coverage: Double = 30.0
    var intensity: Double = 0.40
    var side: ScreenSide = .left
    var autoTriggerEnabled: Bool = false
    var watchedApps: [String] = [
        "whatsapp", "telegram", "discord", "signal", "slack", "teams", "instagram", "messenger"
    ]

    static var fileURL: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        return base.appendingPathComponent("BlurBar/config.json")
    }

    static func load() -> AppConfig {
        guard let data = try? Data(contentsOf: fileURL),
              let cfg = try? JSONDecoder().decode(AppConfig.self, from: data) else {
            return AppConfig()
        }
        return cfg
    }

    func save() {
        let url = Self.fileURL
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        if let data = try? JSONEncoder().encode(self) {
            try? data.write(to: url, options: .atomic)
        }
    }
}

final class BlurOverlayView: NSView {
    let effectView = NSVisualEffectView()
    let tintLayer = CALayer()
    let barLayer = CAShapeLayer()
    let pillLayer = CALayer()
    let pillText = CATextLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor

        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.wantsLayer = true
        addSubview(effectView)

        tintLayer.actions = ["bounds": NSNull(), "position": NSNull(), "backgroundColor": NSNull(), "opacity": NSNull()]
        layer?.addSublayer(tintLayer)

        barLayer.fillColor = NSColor(calibratedWhite: 165.0 / 255.0, alpha: 0.40).cgColor
        barLayer.actions = ["path": NSNull(), "fillColor": NSNull()]
        layer?.addSublayer(barLayer)

        pillLayer.backgroundColor = NSColor(calibratedWhite: 0, alpha: 0.40).cgColor
        pillLayer.cornerRadius = 12
        pillLayer.opacity = 0
        pillText.font = NSFont.systemFont(ofSize: 11)
        pillText.fontSize = 11
        pillText.foregroundColor = NSColor(calibratedWhite: 1, alpha: 0.80).cgColor
        pillText.alignmentMode = .center
        pillText.contentsScale = NSScreen.main?.backingScaleFactor ?? 2.0
        pillLayer.addSublayer(pillText)
        layer?.addSublayer(pillLayer)
    }

    required init?(coder: NSCoder) { fatalError("unused") }
    override var isFlipped: Bool { true }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    var config = AppConfig.load()
    var statusItem: NSStatusItem!
    var overlayWin: NSWindow!
    var hitzoneWin: NSWindow!
    var overlayView: BlurOverlayView!

    var autoMatched = true
    var hovering = false
    var dragging = false
    var peeking = false
    var movedDuringPress = false
    var pressDownPoint = NSPoint.zero

    var currentLinePos: CGFloat = 0
    var targetLinePos: CGFloat = 0
    var vl: CGFloat = 0
    var currentBlobPos: CGFloat = 0
    var targetBlobPos: CGFloat = 0
    var vb: CGFloat = 0
    var currentBlobW: CGFloat = 0
    var targetBlobW: CGFloat = 0
    var vbw: CGFloat = 0
    var currentBlobH: CGFloat = 60
    var targetBlobH: CGFloat = 60
    var vbh: CGFloat = 0
    var blobDir: CGFloat = 1

    var animTimer: Timer?
    var peekTimer: Timer?
    var pillTimer: Timer?

    func screenFrame() -> NSRect {
        NSScreen.main?.frame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
    }

    func axisLen() -> CGFloat {
        let f = screenFrame()
        return config.side.isHorizontal ? f.height : f.width
    }

    func crossLen() -> CGFloat {
        let f = screenFrame()
        return config.side.isHorizontal ? f.width : f.height
    }

    func defaultDir(_ side: ScreenSide) -> CGFloat {
        (side == .left || side == .top) ? 1 : -1
    }

    func coverageToPos(_ cov: Double, _ side: ScreenSide) -> CGFloat {
        let frac = CGFloat(max(0.01, min(0.99, cov / 100.0)))
        let len = axisLen()
        let p = (side == .left || side == .top) ? len * frac : len * (1 - frac)
        return max(10, min(len - 10, p))
    }

    func posToCoverage(_ pos: CGFloat, _ side: ScreenSide) -> Double {
        let len = max(1, axisLen())
        let raw = (side == .left || side == .top) ? (pos / len) * 100.0 : ((len - pos) / len) * 100.0
        return Double(max(0, min(100, raw)))
    }

    var isEffectivelyVisible: Bool {
        config.enabled && (!config.autoTriggerEnabled || autoMatched)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        let frame = screenFrame()

        let initPos = coverageToPos(config.coverage, config.side)
        currentLinePos = initPos
        targetLinePos = initPos
        currentBlobPos = crossLen() * 0.5
        targetBlobPos = currentBlobPos
        blobDir = defaultDir(config.side)

        overlayWin = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        overlayWin.isOpaque = false
        overlayWin.backgroundColor = .clear
        overlayWin.level = .statusBar
        overlayWin.ignoresMouseEvents = true
        overlayWin.hasShadow = false
        overlayWin.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        overlayView = BlurOverlayView(frame: NSRect(origin: .zero, size: frame.size))
        overlayWin.contentView = overlayView

        hitzoneWin = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 44, height: frame.height), styleMask: [.borderless], backing: .buffered, defer: false)
        hitzoneWin.isOpaque = false
        hitzoneWin.backgroundColor = NSColor(calibratedWhite: 0, alpha: 0.005)
        hitzoneWin.level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 1)
        hitzoneWin.hasShadow = false
        hitzoneWin.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        let hzView = HitzoneView(delegate: self)
        hitzoneWin.contentView = hzView

        setupMenu()
        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(frontAppChanged(_:)),
            name: NSWorkspace.didActivateApplicationNotification,
            object: nil
        )
        updateVisibility()
    }

    func setupMenu() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        statusItem.button?.title = "◧"
        statusItem.button?.toolTip = "BlurBar"
        rebuildMenu()
    }

    func rebuildMenu() {
        let menu = NSMenu()
        let toggle = NSMenuItem(title: "BlurBar On", action: #selector(toggleEnabled), keyEquivalent: "")
        toggle.target = self
        toggle.state = config.enabled ? .on : .off
        menu.addItem(toggle)
        menu.addItem(.separator())

        for mode in BlurMode.allCases {
            let item = NSMenuItem(title: mode.title, action: #selector(selectMode(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = mode.rawValue
            item.state = (config.mode == mode) ? .on : .off
            menu.addItem(item)
        }
        menu.addItem(.separator())

        let orientItem = NSMenuItem(title: "Orientation", action: nil, keyEquivalent: "")
        let orientSub = NSMenu()
        for side in ScreenSide.allCases {
            let sItem = NSMenuItem(title: side.title, action: #selector(selectSide(_:)), keyEquivalent: "")
            sItem.target = self
            sItem.representedObject = side.rawValue
            sItem.state = (config.side == side) ? .on : .off
            orientSub.addItem(sItem)
        }
        orientItem.submenu = orientSub
        menu.addItem(orientItem)

        let autoItem = NSMenuItem(title: "Auto-Show for Social Apps", action: #selector(toggleAutoApps), keyEquivalent: "")
        autoItem.target = self
        autoItem.state = config.autoTriggerEnabled ? .on : .off
        menu.addItem(autoItem)

        let resetItem = NSMenuItem(title: "Reset Position (30%)", action: #selector(resetPos), keyEquivalent: "")
        resetItem.target = self
        menu.addItem(resetItem)

        menu.addItem(.separator())
        let quit = NSMenuItem(title: "Quit", action: #selector(quitApp), keyEquivalent: "q")
        quit.target = self
        menu.addItem(quit)
        statusItem.menu = menu
    }

    @objc func toggleEnabled() {
        config.enabled.toggle()
        config.save()
        updateVisibility()
        rebuildMenu()
    }

    @objc func selectMode(_ sender: NSMenuItem) {
        if let raw = sender.representedObject as? String, let m = BlurMode(rawValue: raw) {
            config.mode = m
            config.enabled = true
            config.save()
            updateVisibility()
            showPill(m.rawValue, autoHide: true)
            rebuildMenu()
        }
    }

    @objc func selectSide(_ sender: NSMenuItem) {
        if let raw = sender.representedObject as? String, let s = ScreenSide(rawValue: raw) {
            config.side = s
            let pos = coverageToPos(config.coverage, s)
            currentLinePos = pos
            targetLinePos = pos
            vl = 0
            currentBlobW = 0
            targetBlobW = 0
            hovering = false
            dragging = false
            peeking = false
            blobDir = defaultDir(s)
            currentBlobPos = crossLen() * 0.5
            targetBlobPos = currentBlobPos
            config.save()
            renderNow()
            rebuildMenu()
        }
    }

    @objc func toggleAutoApps() {
        config.autoTriggerEnabled.toggle()
        config.save()
        evaluateFrontApp()
        updateVisibility()
        rebuildMenu()
    }

    @objc func resetPos() {
        config.coverage = 30.0
        config.intensity = 0.40
        targetLinePos = coverageToPos(30.0, config.side)
        config.save()
        ensureAnimating()
    }

    @objc func quitApp() { NSApp.terminate(nil) }

    @objc func frontAppChanged(_ note: Notification) {
        evaluateFrontApp()
    }

    func evaluateFrontApp() {
        guard config.autoTriggerEnabled else {
            autoMatched = true
            return
        }
        guard let app = NSWorkspace.shared.frontmostApplication else { return }
        if app.processIdentifier == ProcessInfo.processInfo.processIdentifier { return }
        let name = (app.localizedName ?? "").lowercased()
        let bundle = (app.bundleIdentifier ?? "").lowercased()
        let matched = config.watchedApps.contains { !($0.isEmpty) && (name.contains($0) || bundle.contains($0)) }
        if matched != autoMatched {
            autoMatched = matched
            updateVisibility()
        }
    }

    func updateVisibility() {
        if isEffectivelyVisible {
            overlayWin.orderFrontRegardless()
            hitzoneWin.orderFrontRegardless()
            renderNow()
        } else {
            stopAnimating()
            overlayWin.orderOut(nil)
            hitzoneWin.orderOut(nil)
        }
    }

    func showPill(_ text: String, autoHide: Bool) {
        pillTimer?.invalidate()
        let f = overlayView.bounds
        let w: CGFloat = 96
        let h: CGFloat = 24
        overlayView.pillLayer.frame = CGRect(x: (f.width - w) * 0.5, y: f.height - 18 - h, width: w, height: h)
        overlayView.pillText.frame = CGRect(x: 0, y: 4, width: w, height: h - 4)
        overlayView.pillText.string = text
        overlayView.pillLayer.opacity = 1
        if autoHide {
            pillTimer = Timer.scheduledTimer(withTimeInterval: 1.2, repeats: false) { [weak self] _ in
                self?.overlayView.pillLayer.opacity = 0
            }
        }
    }

    func renderNow() {
        let f = screenFrame()
        let w = f.width
        let h = f.height
        let pos = currentLinePos
        let covRect: NSRect
        switch config.side {
        case .left: covRect = NSRect(x: 0, y: 0, width: max(0, min(w, pos)), height: h)
        case .right: covRect = NSRect(x: max(0, min(w, pos)), y: 0, width: max(0, w - pos), height: h)
        case .top: covRect = NSRect(x: 0, y: 0, width: w, height: max(0, min(h, pos)))
        case .bottom: covRect = NSRect(x: 0, y: max(0, min(h, pos)), width: w, height: max(0, h - pos))
        }

        let t = CGFloat(max(0, min(1, config.intensity)))
        if peeking || !isEffectivelyVisible {
            overlayView.effectView.isHidden = true
            overlayView.tintLayer.isHidden = true
        } else {
            overlayView.tintLayer.isHidden = false
            overlayView.tintLayer.frame = covRect
            overlayView.tintLayer.backgroundColor = config.mode.tintColor(intensity: t).cgColor
            if config.mode == .tint || t <= 0.001 {
                overlayView.effectView.isHidden = true
            } else {
                overlayView.effectView.isHidden = false
                overlayView.effectView.material = config.mode.material
                overlayView.effectView.frame = covRect
                overlayView.effectView.alphaValue = t
            }
        }

        // Divider bar + Bezier blob handle
        let path = CGMutablePath()
        let hw: CGFloat = 1.0
        let hh = currentBlobH * 0.5
        let bw = max(0, currentBlobW)
        if !config.side.isHorizontal {
            if bw < 0.5 {
                path.addRect(CGRect(x: pos - hw, y: 0, width: 2, height: h))
            } else {
                let s: CGFloat = blobDir >= 0 ? 1 : -1
                let edge = pos + s * hw
                let opp = pos - s * hw
                let tip = edge + s * bw
                path.move(to: CGPoint(x: opp, y: 0))
                path.addLine(to: CGPoint(x: edge, y: 0))
                path.addLine(to: CGPoint(x: edge, y: currentBlobPos - hh))
                path.addCurve(to: CGPoint(x: tip, y: currentBlobPos), control1: CGPoint(x: edge, y: currentBlobPos - hh * 0.4), control2: CGPoint(x: tip, y: currentBlobPos - hh * 0.5))
                path.addCurve(to: CGPoint(x: edge, y: currentBlobPos + hh), control1: CGPoint(x: tip, y: currentBlobPos + hh * 0.5), control2: CGPoint(x: edge, y: currentBlobPos + hh * 0.4))
                path.addLine(to: CGPoint(x: edge, y: h))
                path.addLine(to: CGPoint(x: opp, y: h))
                path.closeSubpath()
            }
            let winY = f.minY
            hitzoneWin.setFrame(NSRect(x: f.minX + pos - 22, y: winY, width: 44, height: h), display: false)
        } else {
            if bw < 0.5 {
                path.addRect(CGRect(x: 0, y: pos - hw, width: w, height: 2))
            } else {
                let s: CGFloat = blobDir >= 0 ? 1 : -1
                let edge = pos + s * hw
                let opp = pos - s * hw
                let tip = edge + s * bw
                path.move(to: CGPoint(x: 0, y: opp))
                path.addLine(to: CGPoint(x: 0, y: edge))
                path.addLine(to: CGPoint(x: currentBlobPos - hh, y: edge))
                path.addCurve(to: CGPoint(x: currentBlobPos, y: tip), control1: CGPoint(x: currentBlobPos - hh * 0.4, y: edge), control2: CGPoint(x: currentBlobPos - hh * 0.5, y: tip))
                path.addCurve(to: CGPoint(x: currentBlobPos + hh, y: edge), control1: CGPoint(x: currentBlobPos + hh * 0.5, y: tip), control2: CGPoint(x: currentBlobPos + hh * 0.4, y: edge))
                path.addLine(to: CGPoint(x: w, y: edge))
                path.addLine(to: CGPoint(x: w, y: opp))
                path.closeSubpath()
            }
            // Convert flipped top-down pos to AppKit bottom-up screen coordinate
            let hzY = f.maxY - pos - 22
            hitzoneWin.setFrame(NSRect(x: f.minX, y: hzY, width: w, height: 44), display: false)
        }

        let barAlpha: CGFloat = peeking ? 0.22 : ((hovering || dragging) ? 0.85 : 0.40)
        overlayView.barLayer.fillColor = NSColor(calibratedWhite: 165.0 / 255.0, alpha: barAlpha).cgColor
        overlayView.barLayer.path = path
    }

    func step(_ cur: inout CGFloat, _ tgt: CGFloat, _ vel: inout CGFloat, _ k: CGFloat, _ d: CGFloat) {
        vel += (tgt - cur) * k
        vel *= d
        cur += vel
    }

    func ensureAnimating() {
        if animTimer != nil { return }
        animTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
            self?.tick()
        }
    }

    func stopAnimating() {
        animTimer?.invalidate()
        animTimer = nil
    }

    func tick() {
        step(&currentLinePos, targetLinePos, &vl, 0.12, 0.72)
        step(&currentBlobPos, targetBlobPos, &vb, 0.18, 0.65)
        step(&currentBlobW, targetBlobW, &vbw, 0.20, 0.62)
        step(&currentBlobH, targetBlobH, &vbh, 0.20, 0.62)

        if dragging && !peeking && abs(vl) > 0.3 {
            blobDir = vl > 0 ? 1 : -1
        } else if !dragging {
            blobDir = defaultDir(config.side)
        }

        if peeking {
            targetBlobW = 0
            targetBlobH = 60
        } else if dragging {
            targetBlobW = 20 + min(abs(vl) * 3.0, 38)
            targetBlobH = 60 + min(abs(vb) * 2.2, 44)
        } else if hovering {
            targetBlobW = 20
            targetBlobH = 60
        } else {
            targetBlobW = 0
            targetBlobH = 60
        }

        config.coverage = posToCoverage(currentLinePos, config.side)
        renderNow()

        if !hovering && !dragging && !peeking &&
            abs(vl) < 0.01 && abs(targetLinePos - currentLinePos) < 0.05 &&
            abs(vbw) < 0.01 && abs(targetBlobW - currentBlobW) < 0.05 {
            currentLinePos = targetLinePos
            currentBlobW = targetBlobW
            vl = 0; vb = 0; vbw = 0; vbh = 0
            renderNow()
            stopAnimating()
            config.save()
        }
    }

    func screenPointTopDown() -> NSPoint {
        let f = screenFrame()
        let p = NSEvent.mouseLocation
        return NSPoint(x: p.x - f.minX, y: f.maxY - p.y)
    }

    func onHoverMove() {
        if dragging { return }
        let p = screenPointTopDown()
        let cross = config.side.isHorizontal ? p.x : p.y
        if !hovering {
            hovering = true
            currentBlobPos = cross
        }
        targetBlobPos = cross
        NSCursor.pointingHand.set()
        ensureAnimating()
    }

    func onHoverExit() {
        if dragging { return }
        hovering = false
        NSCursor.arrow.set()
        ensureAnimating()
    }

    func onMouseDown() {
        dragging = true
        hovering = true
        peeking = false
        movedDuringPress = false
        pressDownPoint = screenPointTopDown()
        NSCursor.pointingHand.set()
        peekTimer?.invalidate()
        peekTimer = Timer.scheduledTimer(withTimeInterval: 0.38, repeats: false) { [weak self] _ in
            guard let self = self, self.dragging, !self.movedDuringPress else { return }
            self.peeking = true
            self.showPill("peek", autoHide: false)
            self.renderNow()
            self.ensureAnimating()
        }
        ensureAnimating()
    }

    func onMouseDragged() {
        if !dragging || peeking { return }
        let p = screenPointTopDown()
        if !movedDuringPress && (abs(p.x - pressDownPoint.x) > 3 || abs(p.y - pressDownPoint.y) > 3) {
            movedDuringPress = true
            peekTimer?.invalidate()
            (config.side.isHorizontal ? NSCursor.resizeUpDown : NSCursor.resizeLeftRight).set()
        }
        guard movedDuringPress else { return }
        let f = screenFrame()
        if config.side.isHorizontal {
            targetLinePos = max(10, min(f.height - 10, p.y))
            targetBlobPos = max(22, min(f.width - 22, p.x))
            config.intensity = Double(max(0, min(1, p.x / f.width)))
        } else {
            targetLinePos = max(10, min(f.width - 10, p.x))
            targetBlobPos = max(22, min(f.height - 22, p.y))
            config.intensity = Double(max(0, min(1, 1.0 - (p.y / f.height))))
        }
        renderNow()
        ensureAnimating()
    }

    func onMouseUp() {
        peekTimer?.invalidate()
        let wasPeeking = peeking
        dragging = false
        peeking = false
        if wasPeeking {
            overlayView.pillLayer.opacity = 0
        }
        let p = screenPointTopDown()
        let axis = config.side.isHorizontal ? p.y : p.x
        let onHandle = abs(axis - currentLinePos) < 30
        hovering = onHandle
        (onHandle ? NSCursor.pointingHand : NSCursor.arrow).set()
        config.save()
        renderNow()
        ensureAnimating()
    }
}

final class HitzoneView: NSView {
    weak var delegate: AppDelegate?
    var trackingArea: NSTrackingArea?

    init(delegate: AppDelegate) {
        self.delegate = delegate
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { fatalError("unused") }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let ta = trackingArea { removeTrackingArea(ta) }
        let ta = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .mouseMoved, .activeAlways, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(ta)
        trackingArea = ta
    }

    override func mouseEntered(with event: NSEvent) { delegate?.onHoverMove() }
    override func mouseMoved(with event: NSEvent) { delegate?.onHoverMove() }
    override func mouseExited(with event: NSEvent) { delegate?.onHoverExit() }
    override func mouseDown(with event: NSEvent) { delegate?.onMouseDown() }
    override func mouseDragged(with event: NSEvent) { delegate?.onMouseDragged() }
    override func mouseUp(with event: NSEvent) { delegate?.onMouseUp() }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.run()
