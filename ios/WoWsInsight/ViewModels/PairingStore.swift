import Foundation
import Observation

/// The PC the arena page is paired with.
///
/// This is the second piece of local user data besides the favorites, and it
/// deliberately lives in its own defaults key: it is never part of the
/// favorites archive.
struct PairedPC: Codable, Equatable, Sendable {
    /// The host name the bridge reported; shown in the pairing sheet.
    var name: String?
    /// Candidate addresses, tried in order (a PC can have several NICs).
    var hosts: [String]
    var port: Int
    /// The four-digit pairing key, sent as the bearer token.
    var token: String
    /// Picked by the user when the bridge cannot detect the realm.
    var manualServer: GameServer?
}

/// The pairing key: the four digits shown on the PC, sent as the bearer token.
///
/// The key space is tiny (10,000 keys), so the bridge rate-limits wrong keys.
enum PairingKey {
    static let length = 4

    /// What the user typed, in the form the bridge expects: digits only, at
    /// most `length`, left-padded with zeros (`"482"` → `"0482"`).
    /// `nil` when the input is empty or too long.
    static func normalized(_ raw: String) -> String? {
        let digits = raw.filter { $0.isASCII && $0.isNumber }
        guard !digits.isEmpty, digits.count <= length else { return nil }
        return String(repeating: "0", count: length - digits.count) + digits
    }
}

/// Persists the paired PC in `UserDefaults`.
@MainActor
@Observable
final class PairingStore {
    private(set) var pairing: PairedPC?

    private let defaults: UserDefaults
    private let storageKey: String

    init(defaults: UserDefaults = .standard, storageKey: String = "arena.pairedPC") {
        self.defaults = defaults
        self.storageKey = storageKey
        load()
    }

    func save(_ pairing: PairedPC) {
        self.pairing = pairing
        persist()
    }

    /// Remembers the server the user picked for a bridge that reports none.
    func setManualServer(_ server: GameServer?) {
        guard var pairing, pairing.manualServer != server else { return }
        pairing.manualServer = server
        self.pairing = pairing
        persist()
    }

    /// Forgets this PC: the pairing key is dropped as well, so the next
    /// connection needs a new pairing.
    func forget() {
        pairing = nil
        defaults.removeObject(forKey: storageKey)
    }

    // MARK: - Private

    private func load() {
        guard let data = defaults.data(forKey: storageKey),
              let stored = try? JSONDecoder().decode(PairedPC.self, from: data)
        else {
            return
        }
        pairing = stored
    }

    private func persist() {
        guard let pairing, let data = try? JSONEncoder().encode(pairing) else { return }
        defaults.set(data, forKey: storageKey)
    }
}
