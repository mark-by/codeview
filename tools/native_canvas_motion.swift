import AppKit
import CoreGraphics
import CoreMedia
import Foundation
import ScreenCaptureKit

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("\(message)\n".utf8))
    exit(1)
}

let args = CommandLine.arguments
guard args.count == 2, let pid = pid_t(args[1]), pid > 1,
      let app = NSRunningApplication(processIdentifier: pid),
      app.executableURL?.lastPathComponent == "canvas_native" else {
    fail("usage: native_canvas_motion CANVAS_NATIVE_PID")
}
let windows = (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                         kCGNullWindowID) as? [[String: Any]] ?? []).filter {
    ($0[kCGWindowOwnerPID as String] as? pid_t) == pid
        && ($0[kCGWindowLayer as String] as? Int) == 0
}
guard windows.count == 1, let window = windows.first,
      let rawBounds = window[kCGWindowBounds as String] as? [String: CGFloat],
      let bounds = CGRect(dictionaryRepresentation: rawBounds as CFDictionary),
      let windowID = window[kCGWindowNumber as String] as? Int else {
    fail("expected one on-screen CodeView window for PID \(pid)")
}
final class WindowFrames: NSObject, SCStreamOutput {
    private let lock = NSLock()
    private var times: Set<UInt64> = []

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer,
                of type: SCStreamOutputType) {
        guard type == .screen,
              let info = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false)
                          as? [[SCStreamFrameInfo: Any]])?.first,
              info[.status] as? Int == SCFrameStatus.complete.rawValue,
              let time = info[.displayTime] as? UInt64, time > 0,
              let image = CMSampleBufferGetImageBuffer(sample),
              CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess else { return }
        defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(image) else { return }
        let stride = CVPixelBufferGetBytesPerRow(image)
        let width = CVPixelBufferGetWidth(image)
        let height = CVPixelBufferGetHeight(image)
        var hash: UInt64 = 14_695_981_039_346_656_037
        // Центральная область исключает панели и строку состояния.
        for y in Swift.stride(from: height / 8, to: height * 7 / 8, by: 4) {
            for x in Swift.stride(from: width / 4, to: width * 3 / 4, by: 4) {
                hash = (hash ^ UInt64(base.load(fromByteOffset: y * stride + x * 4, as: UInt32.self)))
                    &* 1_099_511_628_211
            }
        }
        lock.withLock {
            if hash != previousHash { times.insert(time) }
            previousHash = hash
        }
    }

    func inRange(_ start: UInt64, _ end: UInt64) -> [UInt64] {
        lock.withLock { times.filter { start <= $0 && $0 <= end }.sorted() }
    }

    private var previousHash: UInt64?
}

guard CGPreflightScreenCaptureAccess() else { fail("screen recording access is not granted") }
let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
guard let selected = content.windows.first(where: { $0.windowID == CGWindowID(windowID) }) else {
    fail("CodeView window is not available in ScreenCaptureKit")
}
let config = SCStreamConfiguration()
config.width = 768
config.height = Int(768 * bounds.height / bounds.width)
config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
config.pixelFormat = kCVPixelFormatType_32BGRA
config.queueDepth = 3
config.showsCursor = false
let frames = WindowFrames()
let stream = SCStream(filter: SCContentFilter(desktopIndependentWindow: selected),
                      configuration: config, delegate: nil)
try stream.addStreamOutput(frames, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames"))
func startCapture(_ stream: SCStream) async throws {
    try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        stream.startCapture { error in
            if let error { continuation.resume(throwing: error) } else { continuation.resume() }
        }
    }
}
func stopCapture(_ stream: SCStream) async throws {
    try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        stream.stopCapture { error in
            if let error { continuation.resume(throwing: error) } else { continuation.resume() }
        }
    }
}
try await startCapture(stream)
try await Task.sleep(nanoseconds: 350_000_000)

var timebase = mach_timebase_info_data_t()
mach_timebase_info(&timebase)
let nsPerTick = Double(timebase.numer) / Double(timebase.denom)
let anchor = mach_absolute_time()
let wall = Date.now.timeIntervalSince1970 * 1e9
FileHandle.standardOutput.write(Data("READY \(windowID)\n".utf8))
guard let marks = readLine()?.split(separator: " "), marks.count == 2,
      let start = Double(marks[0]), let end = Double(marks[1]),
      wall <= start, start < end else { fail("expected ordered replay timestamps") }
let startTick = anchor + UInt64((start - wall) / nsPerTick)
let endTick = anchor + UInt64((end - wall) / nsPerTick)
try await Task.sleep(nanoseconds: 400_000_000)
try await stopCapture(stream)
print("\(Int(bounds.width))x\(Int(bounds.height)) \(Double(endTick - startTick) * nsPerTick / 1e9)")
for tick in frames.inRange(startTick, endTick) {
    print(Double(tick - startTick) * nsPerTick / 1e6)
}
