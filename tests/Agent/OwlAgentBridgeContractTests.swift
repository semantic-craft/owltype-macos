//
//  OwlAgentBridgeContractTests.swift
//  OwltypeTests
//
//  The Swift side of the agent-bridge contract: every sample in
//  rust/shared/contracts/agent-bridge/samples decodes and encodes back to the same JSON, every
//  sample in samples/invalid is rejected. owl-agent-mcp's contract_samples test runs the same files.
//

import Foundation
import XCTest
@testable import Owltype

final class OwlAgentBridgeContractTests: XCTestCase {
  private typealias Bridge = OwlAgentBridgeProtocol

  private let contract = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .appendingPathComponent("rust/shared/contracts/agent-bridge", isDirectory: true)

  private func samples(_ directory: String) throws -> [(String, OwlJSONValue)] {
    let folder = contract.appendingPathComponent(directory, isDirectory: true)
    return try FileManager.default.contentsOfDirectory(atPath: folder.path)
      .filter { $0.hasSuffix(".json") }
      .sorted()
      .map { name in
        let data = try Data(contentsOf: folder.appendingPathComponent(name))
        return (name, try OwlJSONValue.decodeJSON(from: data))
      }
  }

  private enum SampleError: Error {
    case badSample
  }

  private func decodeResponse(_ value: OwlJSONValue) throws -> Bridge.Response {
    guard case .object(let object) = value else { throw SampleError.badSample }
    let response: Bridge.Response = object["error"] != nil
      ? .failure(try Bridge.decodeStrict(Bridge.Failure.self, from: value))
      : .success(try Bridge.decodeStrict(Bridge.Success.self, from: value))
    switch response {
    case .success(let success) where success.jsonrpc != "2.0": throw Bridge.ContractError.unsupportedJSONRPC
    case .failure(let failure) where failure.jsonrpc != "2.0": throw Bridge.ContractError.unsupportedJSONRPC
    default: return response
    }
  }

  private func encodeRequest(id: Bridge.RequestID, call: Bridge.Call) -> Bridge.Request {
    let params: OwlJSONValue? = switch call {
    case .hello(let value): OwlJSONValue(encoding: value)
    case .owltypeStatus, .templatesList: nil
    case .templateGet(let value): OwlJSONValue(encoding: value)
    case .templateRender(let value): OwlJSONValue(encoding: value)
    case .deliverText(let value): OwlJSONValue(encoding: value)
    case .owltypeSnapshot(let value): value.sections != nil ? OwlJSONValue(encoding: value) : nil
    case .owltypeQuery(let value): OwlJSONValue(encoding: value)
    case .owltypeAct(let value): OwlJSONValue(encoding: value)
    }
    return Bridge.Request(id: id, method: call.method.rawValue, params: params)
  }

  private func decodeResult(_ method: Bridge.Method, _ value: OwlJSONValue) throws -> any Codable {
    switch method {
    case .hello: return try Bridge.decodeStrict(Bridge.HelloResult.self, from: value)
    case .owltypeStatus: return try Bridge.decodeStrict(Bridge.Status.self, from: value)
    case .templatesList: return try Bridge.decodeStrict(Bridge.TemplateList.self, from: value)
    case .templateGet: return try Bridge.decodeStrict(Bridge.TemplateDetail.self, from: value)
    case .templateRender: return try Bridge.decodeStrict(Bridge.Render.self, from: value)
    case .deliverText: return try Bridge.decodeStrict(Bridge.DeliverResult.self, from: value)
    case .owltypeSnapshot: return try Bridge.decodeStrict(Bridge.SnapshotResult.self, from: value)
    case .owltypeQuery: return try Bridge.decodeStrict(Bridge.QueryResult.self, from: value)
    case .owltypeAct: return try Bridge.decodeStrict(Bridge.ActResult.self, from: value)
    }
  }

  /// `<method>.request[.variant].json`, `<method>.response[.variant].json` or `error.<code>.json`.
  private func encodedBack(_ name: String, _ value: OwlJSONValue) throws -> OwlJSONValue {
    let parts = name.replacingOccurrences(of: ".json", with: "").split(separator: ".").map(String.init)
    if parts[0] == "error" {
      guard case .failure(let failure) = try decodeResponse(value) else { throw SampleError.badSample }
      XCTAssertEqual(parts[1], failure.error.code.name, name)
      return OwlJSONValue(encoding: failure)
    }
    guard let method = Bridge.Method(rawValue: parts[0]) else { throw Bridge.ContractError.unknownMethod(parts[0]) }
    switch parts[1] {
    case "request":
      let request = try Bridge.decodeRequest(from: value)
      let call = try request.call()
      XCTAssertEqual(call.method, method, name)
      return OwlJSONValue(encoding: encodeRequest(id: request.id, call: call))
    case "response":
      guard case .success(var success) = try decodeResponse(value) else { throw SampleError.badSample }
      success.result = OwlJSONValue(encoding: try decodeResult(method, success.result))
      return OwlJSONValue(encoding: success)
    default:
      throw SampleError.badSample
    }
  }

  func testValidSamplesRoundTrip() throws {
    let all = try samples("samples")
    XCTAssertGreaterThanOrEqual(all.count, 30)
    for (name, value) in all {
      XCTAssertEqual(try encodedBack(name, value), value, name)
    }
  }

  func testInvalidSamplesAreRejected() throws {
    let all = try samples("samples/invalid")
    XCTAssertFalse(all.isEmpty)
    for (name, value) in all {
      XCTAssertThrowsError(try encodedBack(name, value), name)
    }
  }

  func testSchemaListsMatchTheTypes() throws {
    let schema = try OwlJSONValue.decodeJSON(from: Data(contentsOf: contract.appendingPathComponent("bridge.schema.json")))
    XCTAssertEqual(schema["contractVersion"], .number(Double(Bridge.contractVersion)))
    XCTAssertEqual(schema["protocolVersion"], .number(Double(Bridge.protocolVersion)))
    XCTAssertEqual(schema["methods"], .array(Bridge.Method.allCases.map { .string($0.rawValue) }))
    guard case .object(let codes) = schema["errorCodes"] else { return XCTFail("errorCodes") }
    XCTAssertEqual(codes, Dictionary(uniqueKeysWithValues: Bridge.ErrorCode.allCases.map { ($0.name, .number(Double($0.rawValue))) }))
    XCTAssertEqual(
      schema["deliverStatuses"],
      .array([
        Bridge.DeliverStatus.delivered(verified: true),
        .cancelled,
        .targetChanged(.focusChanged),
        .expired
      ].map { .string($0.name) })
    )
    XCTAssertEqual(schema["targetChangedReasons"], .array(Bridge.TargetChangedReason.allCases.map { .string($0.rawValue) }))
    XCTAssertEqual(schema["snapshotSections"], .array(Bridge.SnapshotSection.allCases.map { .string($0.rawValue) }))
    XCTAssertEqual(schema["queryDomains"], .array(Bridge.QueryDomain.allCases.map { .string($0.rawValue) }))
    XCTAssertEqual(schema["actActions"], .array(Bridge.ActAction.allCases.map { .string($0.rawValue) }))
    let deliver = schema["$defs"]?["deliverParams"]?["properties"]
    guard case .number(let maxLengthNum) = deliver?["text"]?["maxLength"],
      case .number(let minTimeoutNum) = deliver?["timeoutMs"]?["minimum"],
      case .number(let maxTimeoutNum) = deliver?["timeoutMs"]?["maximum"],
      case .number(let defaultTimeoutNum) = deliver?["timeoutMs"]?["default"] else {
      return XCTFail("deliverParams bounds missing from bridge.schema.json")
    }
    let maxLength = Int(maxLengthNum)
    let minTimeout = Int(minTimeoutNum)
    let maxTimeout = Int(maxTimeoutNum)
    let defaultTimeout = Int(defaultTimeoutNum)
    XCTAssertNil(Bridge.DeliverParams(requestId: "r1", text: String(repeating: "a", count: maxLength), timeoutMs: defaultTimeout).invalidField)
    XCTAssertEqual(Bridge.DeliverParams(requestId: "r1", text: String(repeating: "a", count: maxLength + 1), timeoutMs: defaultTimeout).invalidField, "text")
    XCTAssertNil(Bridge.DeliverParams(requestId: "r1", text: "ok", timeoutMs: minTimeout).invalidField)
    XCTAssertEqual(Bridge.DeliverParams(requestId: "r1", text: "ok", timeoutMs: minTimeout - 1).invalidField, "timeoutMs")
    XCTAssertNil(Bridge.DeliverParams(requestId: "r1", text: "ok", timeoutMs: maxTimeout).invalidField)
    XCTAssertEqual(Bridge.DeliverParams(requestId: "r1", text: "ok", timeoutMs: maxTimeout + 1).invalidField, "timeoutMs")

    let queryProps = schema["$defs"]?["queryParams"]?["properties"]
    guard case .number(let minLimitNum) = queryProps?["limit"]?["minimum"],
      case .number(let maxLimitNum) = queryProps?["limit"]?["maximum"],
      case .number(let maxQueryNum) = queryProps?["query"]?["maxLength"] else {
      return XCTFail("queryParams bounds missing from bridge.schema.json")
    }
    XCTAssertNil(Bridge.QueryParams(domain: .pins, limit: Int(minLimitNum), query: String(repeating: "x", count: Int(maxQueryNum))).invalidField)
    XCTAssertEqual(Bridge.QueryParams(domain: .pins, limit: Int(minLimitNum) - 1, query: nil).invalidField, "limit")
    XCTAssertEqual(Bridge.QueryParams(domain: .pins, limit: Int(maxLimitNum) + 1, query: nil).invalidField, "limit")
    XCTAssertEqual(Bridge.QueryParams(domain: .pins, limit: nil, query: String(repeating: "x", count: Int(maxQueryNum) + 1)).invalidField, "query")

    let componentProps = schema["$defs"]?["component"]?["properties"]
    guard case .number(let maxNameNum) = componentProps?["name"]?["maxLength"],
      case .number(let maxVerNum) = componentProps?["version"]?["maxLength"] else {
      return XCTFail("component bounds missing from bridge.schema.json")
    }
    let validHelper = Bridge.Component(name: String(repeating: "a", count: Int(maxNameNum)), version: String(repeating: "1", count: Int(maxVerNum)))
    XCTAssertNil(Bridge.HelloParams(protocolVersion: 1, helper: validHelper, agentClient: validHelper).invalidField)
    let longName = Bridge.Component(name: String(repeating: "a", count: Int(maxNameNum) + 1), version: "1")
    XCTAssertEqual(Bridge.HelloParams(protocolVersion: 1, helper: validHelper, agentClient: longName).invalidField, "agentClient")
    let longVer = Bridge.Component(name: "owltype-mcp", version: String(repeating: "1", count: Int(maxVerNum) + 1))
    XCTAssertEqual(Bridge.HelloParams(protocolVersion: 1, helper: longVer, agentClient: nil).invalidField, "helper")
  }

  func testUnknownFieldInParamsIsInvalidParams() throws {
    let line = Data(#"{"jsonrpc":"2.0","id":1,"method":"deliver_text","params":{"requestId":"a","text":"x","target":"Notes"}}"#.utf8)
    let value = try OwlJSONValue.decodeJSON(from: line)
    let request = try Bridge.decodeRequest(from: value)
    XCTAssertThrowsError(try request.call()) { XCTAssertEqual($0 as? Bridge.ContractError, .invalidParams("params")) }
  }

  func testFloatAndNullOptionalParamsThrowInvalidParamsNotInvalidRequest() throws {
    let cases = [
      #"{"jsonrpc":"2.0","id":20,"method":"owltype_snapshot","params":{"sections":null}}"#,
      #"{"jsonrpc":"2.0","id":30,"method":"owltype_query","params":{"domain":"pins","limit":5.0}}"#,
      #"{"jsonrpc":"2.0","id":41,"method":"owltype_act","params":{"action":"set_keyboard_option","params":{"key":"pageSize","value":6.0}}}"#
    ]
    for raw in cases {
      let value = try OwlJSONValue.decodeJSON(from: Data(raw.utf8))
      let request = try Bridge.decodeRequest(from: value)
      XCTAssertThrowsError(try request.call(), raw) { error in
        guard case Bridge.ContractError.invalidParams = error else {
          return XCTFail("expected invalidParams, got \(error)")
        }
      }
    }
  }
}
