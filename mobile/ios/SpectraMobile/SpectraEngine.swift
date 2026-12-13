import AVFoundation
import CoreGraphics
import Foundation
import SpectraMobileFFI
import UIKit

/// Swift wrapper around the Rust `spectra-mobile` C ABI handle, driving both
/// RGBA frame rendering (`CGImage`) and pull-based stereo PCM audio (`AVAudioEngine`).
final class SpectraEngine: ObservableObject {
    @Published var currentFrame: CGImage?
    @Published var showFilePicker: Bool = false
    @Published var allowMultipleFiles: Bool = false
    @Published var showSubtitlePicker: Bool = false
    @Published var isFullscreen: Bool = false

    private var handle: OpaquePointer?
    private let audioEngine = AVAudioEngine()
    private var sourceNode: AVAudioSourceNode?
    private var pixelBuffer = [UInt8]()
    private var lastTickTime: CFTimeInterval = CACurrentMediaTime()

    private let colorSpace = CGColorSpaceCreateDeviceRGB()

    init() {
        handle = spectra_mobile_create()
        setupAudioEngine()
    }

    deinit {
        audioEngine.stop()
        if let handle = handle {
            spectra_mobile_destroy(handle)
        }
    }

    func openSecurityScopedURL(_ url: URL) {
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed {
                url.stopAccessingSecurityScopedResource()
            }
        }
        openPath(url.path)
    }

    func openPath(_ path: String) {
        guard let handle = handle else { return }
        path.withCString { cPath in
            spectra_mobile_open_path(handle, cPath)
        }
    }

    func loadSubtitle(_ path: String) {
        guard let handle = handle else { return }
        path.withCString { cPath in
            _ = spectra_mobile_load_subtitle(handle, cPath)
        }
    }

    func renderStep(width: Int, height: Int) {
        guard let handle = handle, width > 0, height > 0 else { return }

        let now = CACurrentMediaTime()
        let deltaMs = UInt64(max(1.0, min(100.0, (now - lastTickTime) * 1000.0)))
        lastTickTime = now

        let byteCount = width * height * 4
        if pixelBuffer.count != byteCount {
            pixelBuffer = [UInt8](repeating: 0, count: byteCount)
        }

        pixelBuffer.withUnsafeMutableBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            spectra_mobile_render_frame_rgba(
                handle,
                deltaMs,
                Int32(width),
                Int32(height),
                base
            )
        }

        drainCommands()

        let data = Data(pixelBuffer)
        guard let provider = CGDataProvider(data: data as CFData) else { return }
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue)
        if let image = CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: width * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        ) {
            currentFrame = image
        }
    }

    func onTouchDown(x: Int, y: Int, width: Int, height: Int) {
        guard let handle = handle else { return }
        _ = spectra_mobile_on_touch_down(handle, Int32(x), Int32(y), Int32(width), Int32(height))
        drainCommands()
    }

    func onTouchMove(x: Int, y: Int, width: Int, height: Int) {
        guard let handle = handle else { return }
        spectra_mobile_on_touch_move(handle, Int32(x), Int32(y), 1, Int32(width), Int32(height))
    }

    func onTouchUp() {
        guard let handle = handle else { return }
        spectra_mobile_on_touch_up(handle)
        drainCommands()
    }

    func pause() {
        guard let handle = handle else { return }
        spectra_mobile_pause(handle)
    }

    func openMultipleURLs(_ urls: [URL]) {
        guard let handle = handle, !urls.isEmpty else { return }
        var accessed = [URL]()
        for url in urls where url.startAccessingSecurityScopedResource() {
            accessed.append(url)
        }
        defer {
            for url in accessed {
                url.stopAccessingSecurityScopedResource()
            }
        }
        let paths = urls.map { $0.path }
        let cStrings = paths.map { strdup($0) }
        defer { cStrings.forEach { free($0) } }
        var ptrs = cStrings.map { UnsafePointer($0) }
        spectra_mobile_open_multiple(handle, &ptrs, Int32(ptrs.count))
    }

    func showOsd(_ message: String) {
        guard let handle = handle else { return }
        message.withCString { cMsg in
            spectra_mobile_show_osd(handle, cMsg)
        }
    }

    private func drainCommands() {
        guard let handle = handle else { return }
        while true {
            let cmd = spectra_mobile_poll_command(handle)
            if cmd == 0 { break }
            switch cmd {
            case 1: // OpenFileDialog
                allowMultipleFiles = false
                showFilePicker = true
            case 2: // OpenMultipleDialog
                allowMultipleFiles = true
                showFilePicker = true
            case 4: // OpenSubtitleDialog
                showSubtitlePicker = true
            case 6: // PasteFromClipboard
                if let text = UIPasteboard.general.string {
                    text.withCString { cText in
                        spectra_mobile_paste_text(handle, cText)
                    }
                }
            case 7: // TakeSnapshot
                _ = spectra_mobile_take_snapshot(handle)
            case 8: // ToggleOsFullscreen
                isFullscreen = spectra_mobile_is_fullscreen(handle) != 0
            case 9: // CheckForUpdates
                showOsd("iOS updates are delivered via TestFlight / Xcode")
            default:
                break
            }
        }
    }

    private func setupAudioEngine() {
        guard let format = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: 48_000,
            channels: 2,
            interleaved: true
        ) else {
            return
        }

        let node = AVAudioSourceNode(format: format) { [weak self] _, _, frameCount, audioBufferList -> OSStatus in
            guard let handle = self?.handle else { return noErr }
            let abl = UnsafeMutableAudioBufferListPointer(audioBufferList)
            if let buffer = abl.first, let ptr = buffer.mData?.assumingMemoryBound(to: Float.self) {
                let sampleCount = Int32(frameCount) * 2
                spectra_mobile_pull_audio(handle, ptr, sampleCount)
            }
            return noErr
        }

        sourceNode = node
        audioEngine.attach(node)
        audioEngine.connect(node, to: audioEngine.mainMixerNode, format: format)

        do {
            try AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
            try AVAudioSession.sharedInstance().setActive(true)
            try audioEngine.start()
        } catch {
            print("Spectra audio engine start warning: \(error)")
        }
    }
}
