import Foundation
import Network

// MARK: - Wire types

/// The answer of `GET /v1/hello`, used to make sure the phone talks to a
/// bridge it understands before the pairing key is ever sent.
struct BridgeHello: Sendable, Equatable {
    let app: String?
    let protocolVersion: Int?
    let name: String?
}

/// One snapshot of `GET /v1/arena`.
///
/// Every field is optional: an older or newer bridge that renames a key must
/// not break the page, and `arena` is `null` while no battle is running.
struct BridgeSnapshot: Sendable, Equatable {
    let protocolVersion: Int?
    let rev: Int?
    let gameRunning: Bool?
    let realm: String?
    /// Last modification of `tempArenaInfo.json`, RFC 3339 UTC.
    let arenaModifiedAt: Date?
    let arena: ArenaInfo?

    /// The realm as a known server, when the bridge could detect one.
    var server: GameServer? {
        guard let realm else { return nil }
        return GameServer(rawValue: realm.trimmingCharacters(in: .whitespaces).lowercased())
    }
}

extension BridgeHello: Decodable {
    private enum CodingKeys: String, CodingKey {
        case app
        case protocolVersion = "protocol"
        case name
    }
}

extension BridgeSnapshot: Decodable {
    private enum CodingKeys: String, CodingKey {
        case protocolVersion = "protocol"
        case rev
        case gameRunning
        case realm
        case arenaModifiedAt
        case arena
    }

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        protocolVersion = try? container.decode(Int.self, forKey: .protocolVersion)
        rev = try? container.decode(Int.self, forKey: .rev)
        gameRunning = try? container.decode(Bool.self, forKey: .gameRunning)
        realm = try? container.decode(String.self, forKey: .realm)
        arenaModifiedAt = (try? container.decode(String.self, forKey: .arenaModifiedAt))
            .flatMap(BridgeDate.parse)
        // The bridge forwards the game file verbatim; a payload this decoder
        // cannot read is reported as "no battle" instead of failing the poll.
        arena = try? container.decode(ArenaInfo.self, forKey: .arena)
    }
}

// MARK: - Errors

/// The page never shows these texts: it maps each case to its own copy, so the
/// cases carry nothing but what the page acts on.
enum BridgeError: Error, Sendable, Equatable {
    case invalidURL
    /// The host could not be reached at all (offline, wrong port, firewall).
    case unreachable
    /// The bridge rejected the pairing key.
    case unauthorized
    /// The bridge is rate-limiting wrong keys from this phone (HTTP 429).
    case rateLimited
    /// `app` or `protocol` is not what this client speaks.
    case protocolMismatch
    case badStatus(Int)
    case decoding
}

// MARK: - Hosts

/// Decides whether a host may be reached over plain HTTP.
///
/// The bridge speaks cleartext on the LAN only, so `http://` is built for
/// private addresses and `.local` names exclusively; anything else is
/// requested over HTTPS. Loopback is deliberately not allowed: the bridge
/// listens on the PC, never on the phone itself. The rules mirror Android's
/// `CleartextGuard`.
enum BridgeHost {
    /// Trims the host and drops an interface zone (`192.168.1.5%en0`), which
    /// `URLComponents` cannot put in a URL. Every host that comes from
    /// discovery, storage or the text field goes through this first.
    static func normalized(_ raw: String) -> String {
        var host = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if let zone = host.firstIndex(of: "%") {
            let bracketed = host.hasPrefix("[")
            host = String(host[..<zone]) + (bracketed ? "]" : "")
        }
        return host
    }

    static func isLocalNetwork(_ raw: String) -> Bool {
        let host = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !host.isEmpty, !host.contains(" "), !host.contains("/"), !host.contains("@") else {
            return false
        }

        let bare = host.hasPrefix("[") && host.hasSuffix("]")
            ? String(host.dropFirst().dropLast())
            : host
        if bare.count > ".local".count, bare.lowercased().hasSuffix(".local") { return true }

        if let address = IPv4Address(bare) { return isPrivateIPv4([UInt8](address.rawValue)) }
        if let address = IPv6Address(bare) { return isPrivateIPv6([UInt8](address.rawValue)) }
        return false
    }

    static func scheme(for host: String) -> String {
        isLocalNetwork(host) ? "http" : "https"
    }

    /// RFC 1918 and link-local.
    private static func isPrivateIPv4(_ bytes: [UInt8]) -> Bool {
        guard bytes.count == 4 else { return false }
        switch bytes[0] {
        case 10: return true
        case 172: return bytes[1] & 0xF0 == 16
        case 192: return bytes[1] == 168
        case 169: return bytes[1] == 254
        default: return false
        }
    }

    /// Unique local (fc00::/7) and link-local (fe80::/10).
    private static func isPrivateIPv6(_ bytes: [UInt8]) -> Bool {
        guard bytes.count == 16 else { return false }
        if bytes[0] & 0xFE == 0xFC { return true }
        if bytes[0] == 0xFE, bytes[1] & 0xC0 == 0x80 { return true }
        return false
    }
}

enum BridgeDate {
    /// RFC 3339 in UTC; the fractional form is accepted as well.
    static func parse(_ raw: String) -> Date? {
        let text = raw.trimmingCharacters(in: .whitespaces)
        if let date = try? Date(text, strategy: .iso8601) { return date }
        let withFraction = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
        return try? Date(text, strategy: withFraction)
    }
}

// MARK: - Client

/// Long-polling client of the PC bridge (protocol v1).
///
/// `GET /v1/hello` needs no key; `GET /v1/arena` carries
/// `Authorization: Bearer <4-digit pairing key>` and blocks on the bridge for
/// up to `wait` seconds, so the HTTP timeout must stay above it.
struct BridgeClient: Sendable {
    /// The protocol version this client speaks.
    static let protocolVersion = 1
    static let appIdentifier = "wows-insight-bridge"

    /// How long the bridge holds an unchanged request, and its documented cap.
    static let defaultWait = 25
    static let maxWait = 30
    /// Slack on top of `wait` before `URLSession` gives up on the request.
    static let timeoutSlack: TimeInterval = 10

    let host: String
    let port: Int
    let token: String

    private let session: URLSession

    init(host: String, port: Int, token: String, session: URLSession = BridgeClient.defaultSession) {
        self.host = BridgeHost.normalized(host)
        self.port = port
        self.token = token
        self.session = session
    }

    /// Fails fast instead of waiting for connectivity: the page has its own
    /// backoff and wants to rotate to the next candidate address quickly.
    ///
    /// The bridge is on the local network, so the request never goes through
    /// the system HTTP proxy (a proxy app on the phone would delay or break it).
    private static let defaultSession: URLSession = {
        let configuration = URLSessionConfiguration.default
        configuration.connectionProxyDictionary = [:]
        configuration.waitsForConnectivity = false
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.urlCache = nil
        return URLSession(configuration: configuration)
    }()

    // MARK: Endpoints

    /// Checks that the host really is a bridge this app can talk to.
    func hello() async throws -> BridgeHello {
        var request = URLRequest(url: try url(path: "/v1/hello", query: []))
        request.timeoutInterval = 10
        request.setValue("application/json", forHTTPHeaderField: "Accept")

        let (data, response) = try await send(request)
        guard response.statusCode == 200 else {
            throw BridgeError.badStatus(response.statusCode)
        }

        let hello: BridgeHello
        do {
            hello = try JSONDecoder().decode(BridgeHello.self, from: data)
        } catch {
            throw BridgeError.decoding
        }

        guard hello.app == Self.appIdentifier,
              hello.protocolVersion == Self.protocolVersion
        else {
            throw BridgeError.protocolMismatch
        }
        return hello
    }

    /// Waits for the next change. `nil` means the wait timed out (HTTP 204) and
    /// the caller should poll again straight away.
    ///
    /// A `nil` `rev` makes the bridge answer immediately, which is what the
    /// pairing sheet uses to verify a key.
    func arena(rev: Int?, wait: Int = BridgeClient.defaultWait) async throws -> BridgeSnapshot? {
        let wait = min(max(wait, 0), Self.maxWait)
        var query = [URLQueryItem(name: "wait", value: String(wait))]
        if let rev {
            query.insert(URLQueryItem(name: "rev", value: String(rev)), at: 0)
        }

        var request = URLRequest(url: try url(path: "/v1/arena", query: query))
        request.timeoutInterval = TimeInterval(wait) + Self.timeoutSlack
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")

        let (data, response) = try await send(request)
        switch response.statusCode {
        case 200:
            let snapshot: BridgeSnapshot
            do {
                snapshot = try JSONDecoder().decode(BridgeSnapshot.self, from: data)
            } catch {
                throw BridgeError.decoding
            }
            guard snapshot.protocolVersion == nil
                || snapshot.protocolVersion == Self.protocolVersion
            else {
                throw BridgeError.protocolMismatch
            }
            return snapshot
        case 204:
            return nil
        case 401:
            throw BridgeError.unauthorized
        case 429:
            throw BridgeError.rateLimited
        default:
            throw BridgeError.badStatus(response.statusCode)
        }
    }

    // MARK: Transport

    private func url(path: String, query: [URLQueryItem]) throws -> URL {
        var components = URLComponents()
        components.scheme = BridgeHost.scheme(for: host)
        // `URLComponents` needs IPv6 literals in brackets.
        components.host = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
        components.port = port
        components.path = path
        components.queryItems = query.isEmpty ? nil : query

        guard let url = components.url else { throw BridgeError.invalidURL }
        return url
    }

    private func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
        if Task.isCancelled { throw CancellationError() }
        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw BridgeError.badStatus(0)
            }
            return (data, http)
        } catch let error as URLError where error.code == .cancelled {
            // `URLSession` reports cancellation as a `URLError`; callers treat
            // it as "the page moved on", never as a connection error.
            throw CancellationError()
        } catch is URLError {
            throw BridgeError.unreachable
        }
    }
}
