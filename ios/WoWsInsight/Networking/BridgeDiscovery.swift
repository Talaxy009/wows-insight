import Foundation
import Network
import Observation

/// A PC bridge found on the local network.
///
/// The pairing key is deliberately absent: mDNS TXT records carry `proto` and
/// `name` only, so the user has to type the four digits shown on the PC.
struct DiscoveredBridge: Identifiable, Hashable, Sendable {
    /// Service instance plus domain; stable while the browser keeps seeing it.
    let id: String
    /// The PC's host name, from the TXT record or the instance name.
    let name: String
    /// Resolved host name and addresses; the pairing sheet tries them in order.
    let hosts: [String]
    let port: Int

    var host: String? { hosts.first }
}

/// Browses `_wowsinsight._tcp` with `Network.framework`.
///
/// Browsing needs the local-network permission and `NSBonjourServices` in the
/// Info.plist; without them the browser simply never reports a result, which
/// leaves the manual address fields in the pairing sheet as the fallback.
@MainActor
@Observable
final class BridgeDiscovery {
    /// Bridges that have been resolved to a host and a port.
    private(set) var bridges: [DiscoveredBridge] = []
    private(set) var isSearching = false

    private var browser: NWBrowser?
    private var resolutions: [String: ServiceResolution] = [:]
    private var candidates: [String: Candidate] = [:]
    private var resolved: [String: Resolved] = [:]

    static let serviceType = "_wowsinsight._tcp"

    func start() {
        guard browser == nil else { return }

        let parameters = NWParameters()
        parameters.includePeerToPeer = true
        let browser = NWBrowser(
            for: .bonjourWithTXTRecord(type: Self.serviceType, domain: nil),
            using: parameters
        )

        browser.stateUpdateHandler = { [weak self] state in
            // `waiting` covers the case where the local-network permission is
            // still pending, so the sheet keeps saying "searching".
            let searching: Bool
            switch state {
            case .setup, .ready, .waiting: searching = true
            default: searching = false
            }
            Task { @MainActor in self?.isSearching = searching }
        }

        browser.browseResultsChangedHandler = { [weak self] results, _ in
            Task { @MainActor in self?.apply(results) }
        }

        browser.start(queue: .main)
        self.browser = browser
        isSearching = true
    }

    func stop() {
        browser?.stateUpdateHandler = nil
        browser?.browseResultsChangedHandler = nil
        browser?.cancel()
        browser = nil

        for resolution in resolutions.values { resolution.cancel() }
        resolutions.removeAll()
        candidates.removeAll()
        resolved.removeAll()
        bridges = []
        isSearching = false
    }

    // MARK: - Browsing

    private func apply(_ results: Set<NWBrowser.Result>) {
        var seen = Set<String>()
        for result in results {
            guard let candidate = Candidate(result: result) else { continue }
            seen.insert(candidate.id)
            candidates[candidate.id] = candidate
            resolve(candidate, endpoint: result.endpoint)
        }

        for id in Array(candidates.keys) where !seen.contains(id) {
            candidates[id] = nil
            resolved[id] = nil
            resolutions.removeValue(forKey: id)?.cancel()
        }
        publish()
    }

    /// The browsed endpoint has no host or port, so the service is resolved
    /// through mDNS. Reading the addresses from the record (instead of
    /// connecting and asking the path) keeps a proxy or VPN on the phone from
    /// answering with its own address.
    private func resolve(_ candidate: Candidate, endpoint: NWEndpoint) {
        guard resolutions[candidate.id] == nil, resolved[candidate.id] == nil,
              case let .service(name, type, domain, _) = endpoint
        else { return }

        let id = candidate.id
        let resolution = ServiceResolution(name: name, type: type, domain: domain) { [weak self] result in
            guard let self else { return }
            self.resolutions[id] = nil
            if let result, self.candidates[id] != nil {
                // Loopback and other non-LAN addresses are of no use to a
                // phone; link-local ones are tried last.
                let reachable = result.hosts.filter(BridgeHost.isLocalNetwork)
                let ordered = reachable.filter { !$0.hasPrefix("169.254.") }
                    + reachable.filter { $0.hasPrefix("169.254.") }
                if !ordered.isEmpty {
                    self.resolved[id] = Resolved(hosts: ordered, port: result.port)
                }
            }
            self.publish()
        }
        resolutions[id] = resolution
        resolution.start()
    }

    private func publish() {
        bridges = candidates.values
            .compactMap { candidate in
                guard let resolved = resolved[candidate.id] else { return nil }
                return DiscoveredBridge(
                    id: candidate.id,
                    name: candidate.name,
                    hosts: resolved.hosts,
                    port: resolved.port
                )
            }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    // MARK: - Conversion

    private struct Candidate {
        let id: String
        let name: String

        init?(result: NWBrowser.Result) {
            guard case let .service(name, _, domain, _) = result.endpoint else { return nil }
            var txtName: String?
            if case let .bonjour(record) = result.metadata {
                txtName = Self.text(record.getEntry(for: "name"))
            }
            let trimmed = name.trimmed
            self.id = "\(trimmed)|\(domain)|\(name)"
            self.name = txtName?.trimmed.nilIfEmpty ?? (trimmed.nilIfEmpty ?? name)
        }

        private static func text(_ entry: NWTXTRecord.Entry?) -> String? {
            switch entry {
            case .string(let value): value
            case .data(let data): String(data: data, encoding: .utf8)
            default: nil
            }
        }
    }

    fileprivate struct Resolved {
        let hosts: [String]
        let port: Int
    }
}

/// Resolves one Bonjour service to its IPv4 addresses and port.
///
/// The bridge only listens on IPv4, and an IPv6 link-local address carries an
/// interface zone (`fe80::1%en0`) that cannot be put in a URL, so IPv6 is
/// skipped. The addresses are formatted from the raw `sockaddr`, which has no
/// zone to begin with.
@MainActor
private final class ServiceResolution: NSObject, NetServiceDelegate {
    private static let timeout: TimeInterval = 5

    private let service: NetService
    private var completion: ((BridgeDiscovery.Resolved?) -> Void)?

    init(
        name: String,
        type: String,
        domain: String,
        completion: @escaping (BridgeDiscovery.Resolved?) -> Void
    ) {
        service = NetService(
            domain: domain.hasSuffix(".") ? domain : domain + ".",
            type: type.hasSuffix(".") ? type : type + ".",
            name: name
        )
        self.completion = completion
        super.init()
    }

    func start() {
        service.delegate = self
        service.schedule(in: .main, forMode: .common)
        service.resolve(withTimeout: Self.timeout)
    }

    func cancel() {
        completion = nil
        service.delegate = nil
        service.stop()
    }

    nonisolated func netServiceDidResolveAddress(_ sender: NetService) {
        let addresses = sender.addresses ?? []
        let port = sender.port
        let hostName = sender.hostName
        Task { @MainActor in
            // The callback fires once the first address is known; the rest of
            // the host's records arrive later, so ask the resolver for them.
            var hosts = Self.ipv4Hosts(in: addresses)
            if let hostName {
                for extra in await Self.lookupIPv4(hostName) where !hosts.contains(extra) {
                    hosts.append(extra)
                }
            }
            finish(hosts.isEmpty || port <= 0 ? nil : BridgeDiscovery.Resolved(hosts: hosts, port: port))
        }
    }

    nonisolated func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        MainActor.assumeIsolated { finish(nil) }
    }

    private func finish(_ result: BridgeDiscovery.Resolved?) {
        let completion = completion
        self.completion = nil
        service.delegate = nil
        service.stop()
        completion?(result)
    }

    /// Every IPv4 address `getaddrinfo` (and so mDNS) knows for the host.
    private nonisolated static func lookupIPv4(_ hostName: String) async -> [String] {
        await Task.detached {
            var hints = addrinfo()
            hints.ai_family = AF_INET
            hints.ai_socktype = SOCK_STREAM
            var result: UnsafeMutablePointer<addrinfo>?
            guard getaddrinfo(hostName, nil, &hints, &result) == 0, let first = result else { return [] }
            defer { freeaddrinfo(result) }

            var addresses: [Data] = []
            var node: UnsafeMutablePointer<addrinfo>? = first
            while let current = node {
                if let address = current.pointee.ai_addr {
                    addresses.append(Data(bytes: address, count: Int(current.pointee.ai_addrlen)))
                }
                node = current.pointee.ai_next
            }
            return ipv4Hosts(in: addresses)
        }.value
    }

    private nonisolated static func ipv4Hosts(in addresses: [Data]) -> [String] {
        var hosts: [String] = []
        for data in addresses {
            let host: String? = data.withUnsafeBytes { raw in
                guard raw.count >= MemoryLayout<sockaddr_in>.size,
                      raw.load(as: sockaddr.self).sa_family == sa_family_t(AF_INET)
                else { return nil }
                var address = raw.load(as: sockaddr_in.self).sin_addr
                var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
                guard inet_ntop(AF_INET, &address, &buffer, socklen_t(INET_ADDRSTRLEN)) != nil else {
                    return nil
                }
                return String(decoding: buffer.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
            }
            if let host, !hosts.contains(host) { hosts.append(host) }
        }
        return hosts
    }
}
