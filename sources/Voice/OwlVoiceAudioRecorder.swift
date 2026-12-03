//
//  OwlVoiceAudioRecorder.swift
//  Owltype — Voice Input Subsystem
//

import Accelerate
import AVFoundation
import Foundation
import os

public final class OwlVoiceAudioRecorder: OwlAudioRecordingProtocol, @unchecked Sendable {
  public static let shared = OwlVoiceAudioRecorder()

  public static let maxDuration: TimeInterval = 60.0
  public static let maxPCMBytes = 16000 * 2 * 60 // 1,920,000 bytes
  public static let minDuration: TimeInterval = 0.30
  public static let silenceThresholdRMS: Float = 0.008

  // The coordinator configures these on main before starting a recording.
  public var audioLevelHandler: (@Sendable (Float) -> Void)?
  public var autoStopHandler: (@Sendable () -> Void)?

  private let engine = AVAudioEngine()

  struct Recording: Sendable {
    let generation: UInt64
    let onLevel: (@Sendable (Float) -> Void)?
    let onAutoStop: (@Sendable () -> Void)?
  }

  struct RecorderState {
    var generation: UInt64 = 0
    var isRecording: Bool = false
    var startTime: Date?
    var pcmData: Data = Data()
    var peakRMS: Float = 0.0
    var autoStopTriggered: Bool = false

    mutating func append(_ rawData: Data, rms: Float) -> Bool {
      guard isRecording else { return false }
      peakRMS = max(peakRMS, rms)
      let remaining = max(0, OwlVoiceAudioRecorder.maxPCMBytes - pcmData.count)
      if remaining > 0 {
        pcmData.append(rawData.prefix(remaining))
      }
      if pcmData.count >= OwlVoiceAudioRecorder.maxPCMBytes, !autoStopTriggered {
        autoStopTriggered = true
        return true
      }
      return false
    }
  }

  private let lock = OSAllocatedUnfairLock(initialState: RecorderState())

  public init() {}

  public func startRecording() throws {
    // 1. Check microphone permission
    guard OwlMicrophonePermission.isAuthorized else {
      throw OwlVoiceAudioError.microphonePermissionDenied
    }

    let recording = try beginRecording()

    let input = engine.inputNode
    let nativeFormat = input.outputFormat(forBus: 0)

    guard let targetFormat = AVAudioFormat(
      commonFormat: .pcmFormatInt16,
      sampleRate: 16000,
      channels: 1,
      interleaved: true
    ) else {
      lock.withLock { $0.isRecording = false }
      throw OwlVoiceAudioError.converterCreationFailed
    }

    guard let converter = AVAudioConverter(from: nativeFormat, to: targetFormat) else {
      lock.withLock { $0.isRecording = false }
      throw OwlVoiceAudioError.converterCreationFailed
    }
    input.removeTap(onBus: 0)
    input.installTap(onBus: 0, bufferSize: 1024, format: nativeFormat) { [weak self] buffer, _ in
      self?.processIncomingBuffer(buffer, converter: converter, targetFormat: targetFormat, recording: recording)
    }

    do {
      try engine.start()
    } catch {
      input.removeTap(onBus: 0)
      lock.withLock { $0.isRecording = false }
      throw OwlVoiceAudioError.engineFailedToStart(error.localizedDescription)
    }
  }

  // Recording state is also exercised without a microphone.
  func beginRecording() throws -> Recording {
    let generation = try lock.withLock { state in
      guard !state.isRecording else {
        throw OwlVoiceAudioError.alreadyRecording
      }
      state.generation &+= 1
      state.isRecording = true
      state.startTime = Date()
      state.pcmData = Data(capacity: 32000 * 5)
      state.peakRMS = 0.0
      state.autoStopTriggered = false
      return state.generation
    }
    return Recording(generation: generation, onLevel: audioLevelHandler, onAutoStop: autoStopHandler)
  }

  public func stopRecording() throws -> Data {
    let (wasRecording, pcm, dur, peak) = lock.withLock { state -> (Bool, Data, TimeInterval, Float) in
      let prev = state.isRecording
      state.isRecording = false
      guard prev else {
        return (false, state.pcmData, 0, state.peakRMS)
      }
      let d = state.startTime.map { Date().timeIntervalSince($0) } ?? 0
      return (true, state.pcmData, d, state.peakRMS)
    }

    guard wasRecording else {
      throw OwlVoiceAudioError.recordingTooShort(0)
    }

    engine.stop()
    engine.inputNode.removeTap(onBus: 0)

    // Mis-touch validation
    if dur < Self.minDuration {
      throw OwlVoiceAudioError.recordingTooShort(dur)
    }
    if peak < Self.silenceThresholdRMS {
      throw OwlVoiceAudioError.pureSilence
    }

    return OwlWAVPacker.pack16kMono(pcmData: pcm)
  }

  public func cancelRecording() {
    guard discardRecording() else { return }
    engine.stop()
    engine.inputNode.removeTap(onBus: 0)
  }

  @discardableResult
  func discardRecording() -> Bool {
    lock.withLock { state in
      let prev = state.isRecording
      state.isRecording = false
      state.pcmData.removeAll(keepingCapacity: false)
      return prev
    }
  }

  private func processIncomingBuffer(
    _ buffer: AVAudioPCMBuffer, converter: AVAudioConverter, targetFormat: AVAudioFormat, recording: Recording
  ) {
    guard let channelData = buffer.floatChannelData else { return }

    // 1. RMS Calculation via Accelerate vDSP
    let frameLength = Int(buffer.frameLength)
    guard frameLength > 0 else { return }

    var rms: Float = 0
    vDSP_rmsqv(channelData[0], 1, &rms, vDSP_Length(frameLength))

    // 2. Logarithmic dBFS normalization (-45dB to -5dB) -> 0.0...1.0
    enqueueAudioLevel(Self.normalizedLevel(for: rms), recording: recording)

    // 3. Resample & Convert to 16kHz Int16 Mono
    let sampleRatio = 16000.0 / buffer.format.sampleRate
    let targetCapacity = AVAudioFrameCount(ceil(Double(frameLength) * sampleRatio)) + 32
    guard let outputBuffer = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: targetCapacity) else { return }

    var hasSuppliedInput = false
    var convError: NSError?
    _ = converter.convert(to: outputBuffer, error: &convError) { _, outStatus in
      if hasSuppliedInput {
        outStatus.pointee = .noDataNow
        return nil
      }
      hasSuppliedInput = true
      outStatus.pointee = .haveData
      return buffer
    }

    guard convError == nil,
          outputBuffer.frameLength > 0,
          let int16Ptr = outputBuffer.int16ChannelData?[0] else { return }

    let byteCount = Int(outputBuffer.frameLength) * 2
    let rawData = Data(bytes: int16Ptr, count: byteCount)

    // 4. Thread-safe accumulation and 60s cap check
    appendPCMData(rawData, rms: rms, recording: recording)
  }

  private func isActive(_ recording: Recording) -> Bool {
    lock.withLock { $0.isRecording && $0.generation == recording.generation }
  }

  func enqueueAudioLevel(_ level: Float, recording: Recording) {
    guard let handler = recording.onLevel else { return }
    DispatchQueue.main.async { [weak self] in
      guard self?.isActive(recording) == true else { return }
      handler(level)
    }
  }

  func appendPCMData(_ rawData: Data, rms: Float, recording: Recording) {
    let shouldTriggerAutoStop = lock.withLock { state in
      state.generation == recording.generation && state.append(rawData, rms: rms)
    }
    if shouldTriggerAutoStop, let handler = recording.onAutoStop {
      DispatchQueue.main.async { [weak self] in
        guard self?.isActive(recording) == true else { return }
        handler()
      }
    }
  }

  public static func normalizedLevel(for rms: Float) -> Float {
    if rms < 0.0001 { return 0.0 }
    let dB = 20.0 * log10(max(rms, 0.00001))
    let minDB: Float = -45.0
    let maxDB: Float = -5.0
    let normalized = (dB - minDB) / (maxDB - minDB)
    return min(max(normalized, 0.0), 1.0)
  }
}
