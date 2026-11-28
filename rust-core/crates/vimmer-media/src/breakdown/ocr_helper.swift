// vimmer text recognition helper: macOS Vision (VNRecognizeTextRequest) on still images.
//
// Usage: vimmer-ocr [--langs zh-Hans,en-US,ja-JP] [--fast] IMAGE...
// Prints one JSON line per image, in the order given:
//   {"image":"<path>","ok":true,"lines":[{"text":"..","conf":0.98,"x":0.1,"y":0.2,"w":0.5,"h":0.06}]}
// Boxes are fractions of the image with the origin at the top left. `ok:false` and `error` when an
// image cannot be read. Nothing leaves the machine: Vision runs on the device.
// The first line is {"vision":true,"revision":N,"languages":[..]} describing the recognizer.
import Foundation
import Vision
import CoreGraphics
import ImageIO

func jsonString(_ s: String) -> String {
    var out = "\""
    for u in s.unicodeScalars {
        switch u {
        case "\"": out += "\\\""
        case "\\": out += "\\\\"
        case "\n": out += "\\n"
        case "\r": out += "\\r"
        case "\t": out += "\\t"
        default:
            if u.value < 0x20 { out += String(format: "\\u%04x", u.value) } else { out.unicodeScalars.append(u) }
        }
    }
    return out + "\""
}

func num(_ v: Double) -> String { String(format: "%.4f", v) }

var langs = ["zh-Hans", "en-US", "ja-JP"]
var fast = false
var images: [String] = []
var args = CommandLine.arguments.dropFirst()
while let a = args.first {
    args = args.dropFirst()
    if a == "--langs", let v = args.first { langs = v.split(separator: ",").map(String.init); args = args.dropFirst() }
    else if a == "--fast" { fast = true }
    else { images.append(a) }
}

func makeRequest() -> VNRecognizeTextRequest {
    let r = VNRecognizeTextRequest()
    r.recognitionLevel = fast ? .fast : .accurate
    r.usesLanguageCorrection = true
    if #available(macOS 13.0, *) { r.revision = VNRecognizeTextRequestRevision3 }
    let supported = (try? r.supportedRecognitionLanguages()) ?? []
    let wanted = langs.filter { supported.contains($0) }
    if !wanted.isEmpty { r.recognitionLanguages = wanted }
    return r
}

let probe = makeRequest()
print("{\"vision\":true,\"revision\":\(probe.revision),\"languages\":[\(probe.recognitionLanguages.map(jsonString).joined(separator: ","))]}")
fflush(stdout)

// Images are recognized a few at a time; output keeps the given order.
var results = [String](repeating: "", count: images.count)
let lock = NSLock()
DispatchQueue.concurrentPerform(iterations: images.count) { i in
    let path = images[i]
    var line: String
    if let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
       let img = CGImageSourceCreateImageAtIndex(src, 0, nil) {
        let req = makeRequest()
        let handler = VNImageRequestHandler(cgImage: img, options: [:])
        do {
            try handler.perform([req])
            var parts: [String] = []
            for obs in req.results ?? [] {
                guard let cand = obs.topCandidates(1).first else { continue }
                let b = obs.boundingBox
                parts.append("{\"text\":\(jsonString(cand.string)),\"conf\":\(num(Double(cand.confidence))),\"x\":\(num(Double(b.minX))),\"y\":\(num(Double(1 - b.maxY))),\"w\":\(num(Double(b.width))),\"h\":\(num(Double(b.height)))}")
            }
            line = "{\"image\":\(jsonString(path)),\"ok\":true,\"lines\":[\(parts.joined(separator: ","))]}"
        } catch {
            line = "{\"image\":\(jsonString(path)),\"ok\":false,\"error\":\(jsonString(error.localizedDescription))}"
        }
    } else {
        line = "{\"image\":\(jsonString(path)),\"ok\":false,\"error\":\"cannot read the image\"}"
    }
    lock.lock(); results[i] = line; lock.unlock()
}
for r in results { print(r) }
