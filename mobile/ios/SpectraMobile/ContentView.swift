import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @StateObject private var engine = SpectraEngine()
    @Environment(\.scenePhase) private var scenePhase

    /// Computes an aspect-locked logical render size capped at 960px on the long edge
    /// so UI controls and text are touch-sized and fast (60 fps) on every iPhone and iPad.
    private func logicalSize(for viewSize: CGSize) -> (Int, Int) {
        let vw = max(1.0, viewSize.width)
        let vh = max(1.0, viewSize.height)
        let maxDim: CGFloat = 960.0
        let scale = max(vw, vh) > maxDim ? (maxDim / max(vw, vh)) : 1.0
        let rw = max(320, Int((vw * scale).rounded()))
        let rh = max(240, Int((vh * scale).rounded()))
        return (rw, rh)
    }

    var body: some View {
        GeometryReader { geo in
            let (rw, rh) = logicalSize(for: geo.size)
            let vw = max(1.0, geo.size.width)
            let vh = max(1.0, geo.size.height)

            TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { _ in
                ZStack {
                    Color.black.ignoresSafeArea()
                    if let cgImage = engine.currentFrame {
                        Image(decorative: cgImage, scale: 1.0)
                            .resizable()
                            .interpolation(.medium)
                            .frame(width: geo.size.width, height: geo.size.height)
                    }
                }
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            let x = min(rw - 1, max(0, Int((value.location.x * CGFloat(rw)) / vw)))
                            let y = min(rh - 1, max(0, Int((value.location.y * CGFloat(rh)) / vh)))
                            if value.translation == .zero {
                                engine.onTouchDown(x: x, y: y, width: rw, height: rh)
                            } else {
                                engine.onTouchMove(x: x, y: y, width: rw, height: rh)
                            }
                        }
                        .onEnded { _ in
                            engine.onTouchUp()
                        }
                )
                .onChange(of: geo.size) { _ in
                    engine.renderStep(width: rw, height: rh)
                }
                .task(id: "\(rw)x\(rh)") {
                    while !Task.isCancelled {
                        engine.renderStep(width: rw, height: rh)
                        try? await Task.sleep(nanoseconds: 16_000_000)
                    }
                }
            }
        }
        .background(Color.black)
        .edgesIgnoringSafeArea(engine.isFullscreen ? .all : [])
        .statusBarHidden(engine.isFullscreen)
        .fileImporter(
            isPresented: $engine.showFilePicker,
            allowedContentTypes: [.movie, .audio, .mpeg4Movie, .mp3],
            allowsMultipleSelection: engine.allowMultipleFiles
        ) { result in
            if case .success(let urls) = result {
                if urls.count > 1 {
                    engine.openMultipleURLs(urls)
                } else if let url = urls.first {
                    engine.openSecurityScopedURL(url)
                }
            }
        }
        .fileImporter(
            isPresented: $engine.showSubtitlePicker,
            allowedContentTypes: [.plainText, .data],
            allowsMultipleSelection: false
        ) { result in
            if case .success(let urls) = result, let url = urls.first {
                engine.loadSubtitle(url.path)
            }
        }
        .onChange(of: scenePhase) { newPhase in
            if newPhase == .background {
                engine.pause()
            }
        }
    }
}
