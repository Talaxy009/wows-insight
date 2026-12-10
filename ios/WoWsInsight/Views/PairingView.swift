import SwiftUI

/// Pairs the phone with a PC bridge: pick a PC found on the local network and
/// type its four-digit pairing key, or enter the address, port and key by hand.
struct PairingView: View {
    let store: PairingStore

    @State private var discovery = BridgeDiscovery()
    @State private var host = ""
    @State private var port = ""
    @State private var key = ""
    /// Candidate addresses of the picked PC; all of them are tried in order.
    @State private var candidates: [String] = []
    @State private var selectedID: String?
    @State private var name: String?
    @State private var errorMessage: String?
    @State private var isConnecting = false

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                discoveredSection
                manualSection
            }
            .navigationTitle(L10n.Arena.connect)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.cancel) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Arena.Pair.submit) {
                        Task { await connect() }
                    }
                    .disabled(isConnecting)
                }
            }
        }
        .task {
            discovery.start()
        }
        .onDisappear {
            discovery.stop()
        }
    }

    // MARK: - Sections

    private var discoveredSection: some View {
        Section {
            if discovery.bridges.isEmpty {
                HStack(spacing: 8) {
                    if discovery.isSearching {
                        ProgressView()
                            .controlSize(.small)
                    }
                    Text(discovery.isSearching ? L10n.Arena.Pair.searching : L10n.Arena.Pair.none)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            } else {
                ForEach(discovery.bridges) { bridge in
                    Button {
                        select(bridge)
                    } label: {
                        HStack(spacing: 12) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(bridge.name)
                                    .font(.headline)
                                    .lineLimit(1)
                                Text(detail(of: bridge))
                                    .font(.rowSubtitle)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                            Spacer(minLength: 8)
                            if selectedID == bridge.id {
                                Image(systemName: "checkmark")
                            }
                        }
                    }
                    .buttonStyle(.plain)
                }
            }
        } header: {
            Text(L10n.Arena.Pair.discovered)
        }
    }

    private var manualSection: some View {
        Section {
            TextField(L10n.Arena.Pair.host, text: $host)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .keyboardType(.URL)
            TextField(L10n.Arena.Pair.port, text: $port)
                .keyboardType(.numberPad)
            TextField(L10n.Arena.Pair.token, text: keyBinding)
                .keyboardType(.numberPad)

            if isConnecting {
                HStack(spacing: 8) {
                    ProgressView()
                    Text(L10n.Arena.State.connecting)
                        .foregroundStyle(.secondary)
                }
            }
        } header: {
            Text(L10n.Arena.Pair.manual)
        } footer: {
            if let errorMessage {
                Text(errorMessage)
                    .foregroundStyle(.red)
            }
        }
    }

    // MARK: - Actions

    /// Digits only, at most four: the field cannot hold anything the bridge
    /// would reject as malformed.
    private var keyBinding: Binding<String> {
        Binding(
            get: { key },
            set: { typed in
                key = String(typed.filter { $0.isASCII && $0.isNumber }.prefix(PairingKey.length))
            }
        )
    }

    private func detail(of bridge: DiscoveredBridge) -> String {
        guard let host = bridge.host else { return ":\(bridge.port)" }
        return "\(host):\(bridge.port)"
    }

    /// A discovered PC fills everything but the key, which is never broadcast.
    private func select(_ bridge: DiscoveredBridge) {
        selectedID = bridge.id
        candidates = bridge.hosts
        name = bridge.name
        host = bridge.host ?? ""
        port = String(bridge.port)
    }

    private func connect() async {
        errorMessage = nil

        let trimmedHost = BridgeHost.normalized(host)
        guard BridgeHost.isLocalNetwork(trimmedHost) else {
            errorMessage = L10n.Arena.Pair.errorHost
            return
        }
        guard let portValue = Int(port.trimmingCharacters(in: .whitespaces)),
              (1...65535).contains(portValue)
        else {
            errorMessage = L10n.Arena.Pair.errorPort
            return
        }
        guard let pairingKey = PairingKey.normalized(key) else {
            errorMessage = L10n.Arena.Pair.errorToken
            return
        }

        isConnecting = true
        defer { isConnecting = false }

        // What the user typed or picked comes first, then the PC's other addresses.
        var hosts = [trimmedHost]
        for candidate in candidates.map(BridgeHost.normalized)
        where !candidate.isEmpty && !hosts.contains(candidate) {
            hosts.append(candidate)
        }

        for (index, candidate) in hosts.enumerated() {
            let client = BridgeClient(host: candidate, port: portValue, token: pairingKey)
            do {
                let hello = try await client.hello()
                // Without a `rev` the bridge answers at once, which verifies the
                // key before anything is stored.
                _ = try await client.arena(rev: nil, wait: 1)
                // The address that answered goes first, so the page does not
                // start with one that is known not to work.
                var ordered = hosts
                ordered.insert(ordered.remove(at: index), at: 0)
                store.save(
                    PairedPC(
                        name: hello.name ?? name,
                        hosts: ordered,
                        port: portValue,
                        token: pairingKey,
                        manualServer: store.pairing?.manualServer
                    )
                )
                dismiss()
                return
            } catch let error as BridgeError {
                switch error {
                case .unauthorized:
                    errorMessage = L10n.Arena.Pair.errorUnauthorized
                    return
                case .rateLimited:
                    errorMessage = L10n.Arena.Pair.errorRateLimited
                    return
                case .protocolMismatch:
                    errorMessage = L10n.Arena.Pair.errorProtocol
                    return
                case .unreachable, .invalidURL, .badStatus, .decoding:
                    // Try the next address of this PC before giving up.
                    continue
                }
            } catch {
                if error.isCancellation { return }
                continue
            }
        }

        errorMessage = L10n.Arena.Pair.errorUnreachable
    }
}
