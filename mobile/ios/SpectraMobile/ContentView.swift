import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @StateObject private var engine = SpectraEngine()
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        GeometryReader { geo in
            let w = max(1, Int(geo.size.width))
            let h = max(1, Int(geo.size.height))

            TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { _ in
                ZStack {
                    Color.black.ignoresSafeArea()
                    if let cgImage = engine.currentFrame {
                        Image(decorative: cgImage, scale: 1.0)
                            .resizable()
                            .interpolation(.none)
                            .frame(width: geo.size.width, height: geo.size.height)
                    }
                }
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            let x = Int(value.location.x)
                            let y = Int(value.location.y)
                            if value.translation == .zero {
                                engine.onTouchDown(x: x, y: y, width: w, height: h)
                            } else {
                                engine.onTouchMove(x: x, y: y, width: w, height: h)
                            }
                        }
                        .onEnded { _ in
                            engine.onTouchUp()
                        }
                )
                .onChange(of: geo.size) { _ in
                    engine.renderStep(width: w, height: h)
                }
                .task {
                    while !Task.isCancelled {
                        engine.renderStep(width: w, height: h)
                        try? await Task.sleep(nanoseconds: 16_000_000)
                    }
                }
            }
        }
        .ignoresSafeArea()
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
