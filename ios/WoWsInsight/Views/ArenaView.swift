import SwiftUI
import UIKit

/// The live battle page: the roster of the battle running on the paired PC,
/// with the stats of every player filled in row by row.
struct ArenaView: View {
    @State private var model = ArenaModel()
    @State private var isPairing = false
    @State private var reconnectToken = 0
    @State private var isOnScreen = false

    @Environment(\.scenePhase) private var scenePhase

    /// Restarts long polling when the app comes back to the foreground, when
    /// the pairing changed, or when the user asked for a reconnect.
    private struct PollKey: Equatable {
        let isActive: Bool
        let pairing: PairedPC?
        let token: Int
    }

    private var pollKey: PollKey {
        PollKey(
            isActive: scenePhase == .active,
            pairing: model.pairing.pairing,
            token: reconnectToken
        )
    }

    var body: some View {
        NavigationStack {
            content
                .navigationTitle(L10n.Arena.title)
                .navigationBarTitleDisplayMode(.inline)
                .navigationDestination(for: PlayerTarget.self) { target in
                    PlayerView(account: target.player, server: target.server)
                }
                .toolbar { toolbarContent }
                .sheet(isPresented: $isPairing) {
                    PairingView(store: model.pairing)
                }
        }
        // Cancelled while the app is in the background and restarted at once
        // when it comes back, which is what `isActive` in the key is for.
        .task(id: pollKey) {
            await model.run()
        }
        .onAppear {
            isOnScreen = true
            syncIdleTimer()
        }
        .onDisappear {
            isOnScreen = false
            syncIdleTimer()
        }
        .onChange(of: scenePhase) { _, _ in
            syncIdleTimer()
        }
    }

    // MARK: - States

    @ViewBuilder
    private var content: some View {
        switch model.state {
        case .unpaired:
            unpairedState
        case .connecting:
            // Reconnecting after a return to the foreground keeps the roster
            // of the battle that is still on screen.
            if model.match == nil {
                centeredState(
                    title: L10n.Arena.State.connecting,
                    message: nil,
                    symbol: "desktopcomputer",
                    showsProgress: true,
                    showsRetry: false
                )
            } else {
                battleContent
            }
        case .waiting:
            centeredState(
                title: L10n.Arena.State.waiting,
                message: L10n.Arena.State.waitingMessage,
                symbol: "hourglass",
                showsProgress: false,
                showsRetry: false
            )
        case .disconnected:
            centeredState(
                title: L10n.Arena.State.disconnected,
                message: L10n.Arena.State.disconnectedMessage,
                symbol: "wifi.exclamationmark",
                showsProgress: false,
                showsRetry: true
            )
        case .inBattle:
            battleContent
        }
    }

    private var unpairedState: some View {
        ContentUnavailableView {
            Label(L10n.Arena.Unpaired.title, systemImage: "desktopcomputer")
        } description: {
            Text(L10n.Arena.Unpaired.message)
        } actions: {
            Button(L10n.Arena.connect) { isPairing = true }
                .buttonStyle(.borderedProminent)

            Link(L10n.Arena.Unpaired.download, destination: Self.releasesURL)
        }
    }

    private func centeredState(
        title: String,
        message: String?,
        symbol: String,
        showsProgress: Bool,
        showsRetry: Bool
    ) -> some View {
        ContentUnavailableView {
            Label(title, systemImage: symbol)
        } description: {
            if let message {
                Text(message)
            }
        } actions: {
            if showsProgress {
                ProgressView()
            }
            if showsRetry {
                Button(L10n.Common.retry) { reconnect() }
                    .buttonStyle(.borderedProminent)
            }
        }
    }

    // MARK: - Battle

    private var battleContent: some View {
        DetailScrollView {
            if let match = model.match, ArenaSummaryCard.hasContent(match) {
                ArenaSummaryCard(match: match)
            }

            if model.server == nil {
                serverPrompt
            }

            ArenaSection(title: L10n.Arena.Section.allies, rows: model.allies, server: model.server)
            if !ArenaInfo.hidesEnemyTeam(model.match?.mode) {
                ArenaSection(title: L10n.Arena.Section.enemies, rows: model.enemies, server: model.server)
            }

            Text(L10n.Arena.disclaimer)
                .font(.statNote)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .center)
                .padding(.top, 4)
        }
    }

    /// Shown while the bridge could not name the realm.
    private var serverPrompt: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L10n.Arena.serverPrompt)
                .font(.subheadline)
            Menu {
                serverChoices
            } label: {
                Label(L10n.Arena.Menu.server, systemImage: "globe")
            }
        }
        .cardStyle()
    }

    /// The five servers; the prompt card and the toolbar menu share them.
    @ViewBuilder
    private var serverChoices: some View {
        ForEach(GameServer.allCases) { server in
            Button {
                model.setManualServer(server)
            } label: {
                Text(server.displayName)
            }
        }
    }

    // MARK: - Toolbar

    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        if model.state != .unpaired {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button {
                        reconnect()
                    } label: {
                        Label(L10n.Arena.Menu.reconnect, systemImage: "arrow.clockwise")
                    }

                    if model.needsServerChoice {
                        Menu {
                            serverChoices
                        } label: {
                            Label(L10n.Arena.Menu.server, systemImage: "globe")
                        }
                    }

                    Button(role: .destructive) {
                        model.pairing.forget()
                    } label: {
                        Label(L10n.Arena.Menu.forget, systemImage: "trash")
                    }
                } label: {
                    // A toolbar `Label` renders icon-only, so the connection
                    // state is spelled out like the server menu on the search page.
                    HStack(spacing: 4) {
                        Image(systemName: statusSymbol)
                        Text(statusText)
                            .lineLimit(1)
                    }
                }
                .accessibilityLabel(statusText)
            }
        }
    }

    private var statusSymbol: String {
        switch model.state {
        case .unpaired, .connecting: "ellipsis"
        case .waiting: "hourglass"
        case .inBattle: "checkmark.circle.fill"
        case .disconnected: "wifi.exclamationmark"
        }
    }

    private var statusText: String {
        switch model.state {
        case .unpaired, .connecting: L10n.Arena.State.connecting
        case .waiting: L10n.Arena.State.waiting
        case .inBattle: L10n.Arena.State.connected
        case .disconnected: L10n.Arena.State.disconnected
        }
    }

    // MARK: - Actions

    private static let releasesURL = URL(string: "https://github.com/Talaxy009/wows-insight/releases")!

    private func reconnect() {
        model.resetConnection()
        reconnectToken += 1
    }

    /// Keeps the screen awake while the roster is on screen and the app is in
    /// the foreground; leaving the page restores the system default.
    private func syncIdleTimer() {
        UIApplication.shared.isIdleTimerDisabled = isOnScreen && scenePhase == .active
    }
}

// MARK: - Summary

private struct ArenaSummaryCard: View {
    let match: ArenaMatch

    /// A file that carries neither a map, a mode nor a start time (and is not
    /// a leftover of a previous battle) has nothing to summarize.
    static func hasContent(_ match: ArenaMatch) -> Bool {
        match.isPreviousBattle
            || match.mapName != nil
            || match.mode != nil
            || match.startedText != nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if match.isPreviousBattle {
                VStack(alignment: .leading, spacing: 4) {
                    Label(L10n.Arena.Summary.previous, systemImage: "clock.arrow.circlepath")
                        .font(.headline)
                    Text(L10n.Arena.Summary.previousMessage)
                        .font(.rowSubtitle)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .background(
                    Color.appPlaceholder,
                    in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                )
            }

            VStack(spacing: 8) {
                if let mapName = match.mapName {
                    ArenaInfoRow(title: L10n.Arena.Summary.map, value: mapName)
                }
                // An unknown `matchGroup` fetches random-battle numbers but
                // must not be presented as a battle type.
                if let mode = match.mode {
                    ArenaInfoRow(title: L10n.Arena.Summary.mode, value: mode.label)
                }
                if let startedText = match.startedText {
                    ArenaInfoRow(title: L10n.Arena.Summary.started, value: startedText)
                }
            }

            if ArenaInfo.showsRandomStatsNote(match.mode) {
                Text(L10n.Arena.Summary.statsNote)
                    .font(.rowSubtitle)
                    .foregroundStyle(.secondary)
            }
        }
        .cardStyle()
    }
}

private struct ArenaInfoRow: View {
    let title: String
    let value: String

    var body: some View {
        HStack(alignment: .top) {
            Text(title)
                .foregroundStyle(.secondary)
            Spacer(minLength: 16)
            Text(value)
                .multilineTextAlignment(.trailing)
                .lineLimit(2)
        }
        .font(.subheadline)
    }
}

// MARK: - Roster

private struct ArenaSection: View {
    let title: String
    let rows: [ArenaRow]
    let server: GameServer?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            CardHeader(title: title)

            VStack(spacing: 0) {
                ForEach(rows) { row in
                    rowView(row)

                    if row.id != rows.last?.id {
                        Divider()
                            .padding(.leading, 54)
                    }
                }
            }
            .background(
                Color.appCard,
                in: RoundedRectangle(cornerRadius: 16, style: .continuous)
            )
        }
    }

    /// Without a realm, or before the account has been found by nickname (bots
    /// never are), there is nothing to push.
    @ViewBuilder
    private func rowView(_ row: ArenaRow) -> some View {
        if let server, let accountId = row.accountId {
            NavigationLink(
                value: PlayerTarget(
                    player: PlayerSummary(
                        accountId: accountId,
                        nickname: row.nickname ?? "#\(accountId)"
                    ),
                    server: server
                )
            ) {
                ArenaRowView(row: row)
            }
            .buttonStyle(.plain)
        } else {
            ArenaRowView(row: row)
        }
    }
}

private struct ArenaRowView: View {
    let row: ArenaRow

    var body: some View {
        HStack(spacing: 12) {
            Text(row.ship?.tierLabel ?? StatFormat.placeholder)
                .font(.footnote.weight(.bold))
                .foregroundStyle(.secondary)
                .frame(width: 26, alignment: .leading)

            VStack(alignment: .leading, spacing: 3) {
                line {
                    Text(shipName)
                        .font(.subheadline.weight(.medium))
                        .lineLimit(1)
                } trailing: {
                    rating(row.shipRating, label: L10n.Arena.Row.shipRating)
                }

                line {
                    HStack(spacing: 6) {
                        Text(row.nickname ?? StatFormat.placeholder)
                            .lineLimit(1)
                        if let clanTag = row.clanTag {
                            Text(clanTag)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    .font(.rowSubtitle)
                } trailing: {
                    rating(row.playerRating, label: L10n.Arena.Row.playerRating)
                }

                statusLine
                    .font(.rowSubtitle)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 10)
        .padding(.horizontal, 16)
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityLabel)
    }

    private func line<Leading: View, Trailing: View>(
        @ViewBuilder _ leading: () -> Leading,
        @ViewBuilder trailing: () -> Trailing
    ) -> some View {
        HStack(spacing: 8) {
            leading()
            Spacer(minLength: 8)
            trailing()
        }
    }

    private func rating(_ rating: PlayerRating, label: String) -> some View {
        Text(rating.displayText)
            .font(.subheadline.weight(.bold))
            .monospacedDigit()
            .foregroundStyle(rating.tier.color)
            .accessibilityLabel("\(label) \(rating.displayText)")
    }

    @ViewBuilder
    private var statusLine: some View {
        switch row.shipLoad {
        case .idle:
            EmptyView()
        case .loading:
            HStack(spacing: 6) {
                ProgressView()
                    .controlSize(.mini)
                Text(L10n.Arena.Row.loading)
            }
        case .ready:
            Text(
                L10n.Player.shipSubtitle(
                    type: shipTypeAndNation,
                    battles: StatFormat.integer(row.battles),
                    winRate: StatFormat.percent(row.winRate, digits: 1)
                )
            )
            .lineLimit(1)
        case .noStats:
            Text(L10n.Arena.Row.noStats)
        case .hidden:
            Label(L10n.Arena.Row.hidden, systemImage: "eye.slash")
        case .failed:
            Label(L10n.Arena.Row.failed, systemImage: "exclamationmark.triangle")
        case .skipped:
            Text(L10n.Arena.Row.bot)
        }
    }

    private var shipName: String {
        row.ship?.name ?? L10n.Ship.unknownShip(String(row.shipId))
    }

    /// The ship type followed by its nation ("Destroyer · Japan"), which is
    /// what the type placeholder of the subtitle carries. Without a ship there
    /// is no nation to name, so only the unknown type is shown.
    private var shipTypeAndNation: String {
        guard let ship = row.ship else { return L10n.ShipType.unknown }
        return "\(ship.typeLabel) · \(ship.nation.label)"
    }

    private var accessibilityLabel: String {
        L10n.Arena.Row.accessibility(
            ship: shipName,
            nickname: row.nickname ?? StatFormat.placeholder,
            rating: row.shipRating.displayText,
            winRate: row.shipLoad == .ready
                ? StatFormat.percent(row.winRate, digits: 1)
                : StatFormat.placeholder,
            battles: row.shipLoad == .ready
                ? StatFormat.integer(row.battles)
                : StatFormat.placeholder
        )
    }
}
