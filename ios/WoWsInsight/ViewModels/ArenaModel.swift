import Foundation
import Observation

/// How far one row's stats have got.
enum ArenaRowLoad: Equatable, Sendable {
    /// Nothing was requested yet, because the realm is still unknown.
    case idle
    case loading
    /// The API answered with numbers for this battle type.
    case ready
    /// The player never played this ship, or has no data in this battle type.
    case noStats
    /// The account hides its battle records.
    case hidden
    /// The request failed; the row itself stays visible.
    case failed
    /// Bots and malformed rows: no request is ever sent.
    case skipped
}

/// One roster row with whatever the API has filled in so far.
///
/// Rows are created from the game file immediately and then updated in place,
/// which is why the nickname from the file is kept until the API one arrives.
struct ArenaRow: Identifiable, Equatable, Sendable {
    /// Index in the file's `vehicles[]`, stable for the whole battle.
    let id: Int
    let shipId: Int
    let relation: ArenaRelation
    let isBot: Bool

    /// Found by nickname once the realm is known (the game file carries no
    /// account id); `nil` until then, and for names nobody has.
    var accountId: Int?
    var nickname: String?
    /// The clan's abbreviation only ("[TAG]"): the row has no room for the
    /// full name next to the nickname.
    var clanTag: String?
    var ship: ShipInfo?

    var shipLoad: ArenaRowLoad
    var shipRating: PlayerRating
    var battles: Int
    var winRate: Double

    var playerLoad: ArenaRowLoad
    var playerRating: PlayerRating

    init(participant: ArenaParticipant) {
        id = participant.id
        accountId = nil
        shipId = participant.shipId
        relation = participant.relation
        isBot = participant.isBot
        nickname = participant.name
        clanTag = nil
        ship = nil
        shipLoad = participant.isBot ? .skipped : .idle
        shipRating = .unknown
        battles = 0
        winRate = 0
        playerLoad = participant.isBot ? .skipped : .idle
        playerRating = .unknown
    }
}

/// The live battle page: long-polls the paired PC bridge and fills the roster
/// in with two layers of Yuyuko requests.
///
/// The rows are rendered from the game file straight away and enriched one row
/// at a time: a row resolves its nickname, asks for its own ship and then for
/// the player's overall numbers, while the rows themselves run in parallel. The
/// page therefore never waits for all 24 requests, and a row's second layer no
/// longer waits for every other row's first one.
@MainActor
@Observable
final class ArenaModel {
    /// The states the page shows; see `Views/ArenaView.swift`.
    enum ConnectionState: Equatable, Sendable {
        case unpaired
        case connecting
        /// Connected, but the bridge has no battle to report.
        case waiting
        case inBattle
        case disconnected
    }

    /// First layer (this ship's stats) and second layer (the player's overall
    /// numbers) concurrency caps, shared with the Android client.
    ///
    /// The layers run at the same time for different rows, so up to
    /// `layerOneConcurrency + layerTwoConcurrency` requests can be in flight;
    /// the service answered a dozen at once without complaining.
    static let layerOneConcurrency = 10
    static let layerTwoConcurrency = 8

    let pairing: PairingStore

    private(set) var state: ConnectionState = .unpaired
    private(set) var match: ArenaMatch?
    private(set) var allies: [ArenaRow] = []
    private(set) var enemies: [ArenaRow] = []
    /// The realm the stats were fetched for; `nil` until it is known.
    private(set) var server: GameServer?

    /// `true` while the bridge reports no realm: the menu then lets the user
    /// pick the realm by hand.
    var needsServerChoice: Bool { bridgeRealm == nil }

    private let client: YuyukoClient

    private var rev: Int?
    private var fingerprint: String?
    private var bridgeRealm: GameServer?
    private var runningPairing: PairedPC?
    private var hostIndex = 0
    private var validatedHosts: Set<String> = []
    private var enrichmentTask: Task<Void, Never>?

    /// One account lookup per lower-cased nickname in this battle, shared by
    /// every caller and kept whatever it answered (an account, nobody, or a
    /// failure). Cleared whenever a new battle arrives.
    private var accountLookups: [String: Task<Int?, any Error>] = [:]

    /// One player request per account and battle, shared by every row of that
    /// account. Cleared whenever a new battle arrives.
    private var playerLookups: [Int: Task<ArenaPlayerReport, any Error>] = [:]

    /// One encyclopedia request per ship and battle. Cleared with the rest.
    private var shipNameLookups: [Int: Task<ShipInfo?, any Error>] = [:]

    /// Identifies a layer-1 request: the account is looked up by name, and the
    /// same name on the same ship is only asked for once.
    private struct ShipKey: Hashable, Sendable {
        let name: String
        let shipId: Int
    }

    /// One layer-1 request and the rows of the roster that show its answer.
    private struct ShipJob: Sendable {
        /// The nickname as written in the file.
        let nickname: String
        let shipId: Int
        let rowIDs: [Int]
    }

    init(pairing: PairingStore = PairingStore(), client: YuyukoClient = YuyukoClient()) {
        self.pairing = pairing
        self.client = client
    }

    // MARK: - Polling

    /// Runs the long-polling loop until the surrounding task is cancelled
    /// (app in the background, or a new pairing / reconnect).
    ///
    /// Failures are retried with an exponential backoff of 1 / 2 / 4 / 8 / 16
    /// seconds, capped at 30; one success resets it. Cancellation is not an
    /// error and never surfaces as one. A rejected pairing key ends the loop:
    /// the pairing is dropped and the page asks for a new one.
    func run() async {
        guard let pairing = pairing.pairing else {
            state = .unpaired
            runningPairing = nil
            clearBattle()
            return
        }

        // Ask for a snapshot straight away: a request that waits for a change
        // would leave the page in "connecting" for up to `wait` seconds after
        // every return to the foreground.
        rev = nil
        if runningPairing != pairing {
            // Another PC (or another server picked by hand): nothing of the
            // previous connection can be reused.
            runningPairing = pairing
            validatedHosts.removeAll()
            hostIndex = 0
            clearBattle()
        }

        state = .connecting
        var attempt = 0

        while !Task.isCancelled {
            let hosts = pairing.hosts
            guard !hosts.isEmpty else {
                state = .unpaired
                return
            }

            let host = hosts[hostIndex % hosts.count]
            let bridge = BridgeClient(host: host, port: pairing.port, token: pairing.token)

            do {
                if !validatedHosts.contains(host) {
                    _ = try await bridge.hello()
                    validatedHosts.insert(host)
                }

                // `nil` means the bridge waited without a change (HTTP 204):
                // ask again straight away.
                let snapshot = try await bridge.arena(rev: rev, wait: BridgeClient.defaultWait)
                attempt = 0
                if let snapshot {
                    apply(snapshot)
                } else if state == .connecting || state == .disconnected {
                    // A 204 proves the bridge is reachable; without a new
                    // snapshot the page would stay "disconnected".
                    state = match == nil ? .waiting : .inBattle
                }
            } catch {
                guard !error.isCancellation else { return }
                if let bridgeError = error as? BridgeError {
                    switch bridgeError {
                    case .unreachable, .invalidURL:
                        // Try the next candidate address of this PC.
                        hostIndex += 1
                    case .unauthorized:
                        // The bridge no longer accepts the stored key (it was
                        // reset on the PC). Retrying would only spend the
                        // bridge's failure budget for this phone's address, so
                        // the pairing is dropped and the page goes back to
                        // "not paired". `self.pairing` is the store: the local
                        // `pairing` above shadows it with the `PairedPC` value.
                        self.pairing.forget()
                        state = .unpaired
                        runningPairing = nil
                        clearBattle()
                        return
                    default:
                        break
                    }
                }
                state = .disconnected
                do {
                    try await Task.sleep(for: .seconds(Self.backoff(attempt)))
                } catch {
                    return
                }
                attempt += 1
            }
        }
    }

    /// 1, 2, 4, 8, 16, then 30 seconds for every further attempt.
    static func backoff(_ attempt: Int) -> Double {
        min(30, pow(2, Double(min(attempt, 5))))
    }

    /// Drops the connection state so the next poll asks for a snapshot at once
    /// and re-validates the bridge.
    func resetConnection() {
        rev = nil
        validatedHosts.removeAll()
        hostIndex = 0
        if pairing.pairing != nil {
            state = .connecting
        }
    }

    /// Re-runs the roster enrichment, for example after the user picked a
    /// server by hand.
    func invalidateBattle() {
        rev = nil
        fingerprint = nil
        cancelPendingRequests()
    }

    /// Stores the realm the user picked for a bridge that reports none, and
    /// rebuilds the roster for it. A realm reported by the bridge still wins.
    func setManualServer(_ server: GameServer) {
        pairing.setManualServer(server)
        invalidateBattle()
        resetConnection()
    }

    // MARK: - Snapshots

    private func apply(_ snapshot: BridgeSnapshot) {
        rev = snapshot.rev ?? rev

        // A realm the bridge reports later than the stats were fetched for
        // means the roster has to be fetched again.
        let previousRealm = bridgeRealm
        if let realm = snapshot.server {
            bridgeRealm = realm
            server = realm
        }
        let realmChanged = bridgeRealm != previousRealm && bridgeRealm != nil

        guard let info = snapshot.arena, !info.vehicles.isEmpty else {
            // No battle, or a file without a single row: nothing to show.
            clearBattle()
            state = .waiting
            return
        }

        let next = info.match(
            // An unknown game state is read as "not running", which is the safe
            // reading: the roster is then labelled as the previous battle.
            gameRunning: snapshot.gameRunning ?? false,
            arenaModifiedAt: snapshot.arenaModifiedAt
        )

        if next.fingerprint == fingerprint, !realmChanged {
            // Same battle: only the metadata (previous battle, start time) can
            // have changed, so the rows and their in-flight requests stay.
            match = next
            state = .inBattle
            return
        }

        // A new battle: drop everything that belonged to the previous one.
        fingerprint = next.fingerprint
        cancelPendingRequests()
        match = next
        allies = next.allies.map(ArenaRow.init(participant:))
        enemies = next.enemies.map(ArenaRow.init(participant:))
        state = .inBattle

        startEnrichment(for: next)
    }

    private func clearBattle() {
        fingerprint = nil
        match = nil
        allies = []
        enemies = []
        cancelPendingRequests()
    }

    /// Cancels whatever is still in flight for the previous battle, so none of
    /// its late answers can reach the rows of the next one.
    private func cancelPendingRequests() {
        cancelEnrichment()
        for lookup in accountLookups.values { lookup.cancel() }
        accountLookups.removeAll()
        for lookup in playerLookups.values { lookup.cancel() }
        playerLookups.removeAll()
        for lookup in shipNameLookups.values { lookup.cancel() }
        shipNameLookups.removeAll()
    }

    // MARK: - Enrichment

    private func startEnrichment(for match: ArenaMatch) {
        cancelEnrichment()
        enrichmentTask = Task { [weak self] in
            await self?.enrich(match)
        }
    }

    private func cancelEnrichment() {
        enrichmentTask?.cancel()
        enrichmentTask = nil
    }

    private func enrich(_ match: ArenaMatch) async {
        // A task cancelled before it got to run belongs to a battle that is gone.
        guard !Task.isCancelled else { return }

        // An unknown `matchGroup` still fetches random-battle numbers; the
        // page simply does not claim a battle type. Co-op has no records of its
        // own, so it uses the random-battle ones too.
        let mode = ArenaInfo.statsMode(for: match.mode)

        guard let server = resolveServer() else {
            self.server = nil
            return
        }
        self.server = server

        // Layer 1: one request per (nickname, ship). The game file has no
        // account ids, so each job finds the account by name first. Co-op hides
        // the enemy section, so those rows are never requested.
        let hideEnemies = ArenaInfo.hidesEnemyTeam(match.mode)
        let enemyRows = hideEnemies ? [] : match.enemies
        var shipRowIDs: [ShipKey: [Int]] = [:]
        var shipOrder: [ShipKey] = []
        var nicknames: [ShipKey: String] = [:]
        for row in match.allies + enemyRows where !row.isBot {
            guard let nickname = row.name else { continue }
            let key = ShipKey(name: nickname.lowercased(), shipId: row.shipId)
            if shipRowIDs[key] == nil {
                shipOrder.append(key)
                nicknames[key] = nickname
            }
            shipRowIDs[key, default: []].append(row.id)
        }

        let shipJobs = shipOrder.map { key in
            ShipJob(
                nickname: nicknames[key] ?? key.name,
                shipId: key.shipId,
                rowIDs: shipRowIDs[key] ?? []
            )
        }
        // Both cells are pending from the start: a row's second layer no longer
        // waits for the other rows' first layer.
        updateRows(shipJobs.flatMap(\.rowIDs)) {
            $0.shipLoad = .loading
            $0.playerLoad = .loading
        }

        // Each row runs on its own, so the two layers overlap across rows while
        // a row still asks for its ship before its player.
        let layerOne = RequestLimiter(Self.layerOneConcurrency)
        let layerTwo = RequestLimiter(Self.layerTwoConcurrency)

        await withTaskGroup(of: Void.self) { group in
            for job in shipJobs {
                group.addTask { [weak self] in
                    await self?.loadRow(
                        job,
                        server: server,
                        mode: mode,
                        layerOne: layerOne,
                        layerTwo: layerTwo
                    )
                }
            }
        }
    }

    /// One roster row, start to finish: the account behind the nickname, this
    /// ship, and then the player's overall numbers.
    private func loadRow(
        _ job: ShipJob,
        server: GameServer,
        mode: BattleMode,
        layerOne: RequestLimiter,
        layerTwo: RequestLimiter
    ) async {
        // The search belongs to the first layer, so the same permit bounds the
        // number of name searches too.
        let accountID: Int
        do {
            guard let resolved = try await withPermit(layerOne, {
                try await resolveAccount(nickname: job.nickname, server: server)
            }) else {
                guard !Task.isCancelled else { return }
                // Nobody has this name: there is nothing to show for the row,
                // but its ship can still be named by the encyclopedia.
                updateRows(job.rowIDs) {
                    $0.shipLoad = .noStats
                    $0.playerLoad = .noStats
                }
                await fillShipNameIfNeeded(shipID: job.shipId, server: server, layerOne: layerOne)
                return
            }
            accountID = resolved
        } catch {
            guard !error.isCancellation else { return }
            // A failed lookup ends both cells, like an account without stats.
            let load = Self.rowLoad(for: error)
            updateRows(job.rowIDs) {
                $0.shipLoad = load
                $0.playerLoad = load
            }
            await fillShipNameIfNeeded(shipID: job.shipId, server: server, layerOne: layerOne)
            return
        }
        guard !Task.isCancelled else { return }
        updateRows(job.rowIDs) { $0.accountId = accountID }

        let isHidden: Bool
        do {
            let report = try await withPermit(layerOne, {
                try await client.arenaShipInfo(
                    accountID: accountID,
                    shipID: job.shipId,
                    server: server,
                    mode: mode
                )
            })
            guard !Task.isCancelled else { return }
            updateRows(job.rowIDs) { row in
                if let nickname = report.nickname, !nickname.isEmpty {
                    row.nickname = nickname
                }
                row.clanTag = report.clanTag
                if let ship = report.ship { row.ship = ship }
                row.shipLoad = report.isHidden ? .hidden : (report.hasStats ? .ready : .noStats)
                // A hidden account has no player cell to wait for either.
                if report.isHidden { row.playerLoad = .hidden }
                row.shipRating = report.rating
                row.battles = report.battles
                row.winRate = report.winRate
            }
            isHidden = report.isHidden
        } catch {
            guard !error.isCancellation else { return }
            // The row keeps the nickname and the ship name it already has.
            let load = Self.rowLoad(for: error)
            updateRows(job.rowIDs) {
                $0.shipLoad = load
                if load == .hidden { $0.playerLoad = load }
            }
            isHidden = load == .hidden
        }
        // A hidden account has no player cell to wait for either, but the
        // ship name is not part of what it hides.
        guard !isHidden else {
            await fillShipNameIfNeeded(shipID: job.shipId, server: server, layerOne: layerOne)
            return
        }

        // The ship name belongs to the ship cell, so it is filled before the
        // player's cell and asked for once per ship and battle.
        await fillShipNameIfNeeded(shipID: job.shipId, server: server, layerOne: layerOne)
        guard !Task.isCancelled else { return }

        // Layer 2: the player's overall numbers, as soon as this row's own
        // layer 1 has answered.
        do {
            let report = try await resolvePlayer(
                accountID: accountID,
                server: server,
                mode: mode,
                limiter: layerTwo
            )
            guard !Task.isCancelled else { return }
            updateRows(job.rowIDs) { row in
                row.playerRating = report.rating
                row.playerLoad = report.isHidden ? .hidden : (report.hasStats ? .ready : .noStats)
                // A profile without public records hides both cells.
                if report.isHidden { row.shipLoad = .hidden }
            }
        } catch {
            guard !error.isCancellation else { return }
            let load = Self.rowLoad(for: error)
            updateRows(job.rowIDs) { $0.playerLoad = load }
        }
    }

    /// `realm` from the bridge, then the server the user picked by hand.
    ///
    /// There is no lookup in between: the game file has no account ids to ask
    /// a realm for, so without either the page asks the user to pick one.
    private func resolveServer() -> GameServer? {
        bridgeRealm ?? pairing.pairing?.manualServer
    }

    /// The account behind a nickname, searched once per battle: concurrent
    /// callers of the same name wait for the first answer.
    private func resolveAccount(nickname: String, server: GameServer) async throws -> Int? {
        let key = nickname.lowercased()
        if let lookup = accountLookups[key] { return try await lookup.value }
        // The table is cleared when a battle (or its realm) changes, so a
        // cancelled row must not insert an answer for the battle that is gone.
        try Task.checkCancellation()
        let client = client
        let lookup = Task { try await client.arenaAccountID(nickname: nickname, server: server) }
        accountLookups[key] = lookup
        return try await lookup.value
    }

    /// Runs `operation` while holding one of the limiter's permits.
    ///
    /// A queued row may only get its permit after its battle was cancelled, so
    /// the cancellation is checked as soon as the slot is granted: without that
    /// a cancelled row would still start a request for a battle that is gone.
    private func withPermit<T>(
        _ limiter: RequestLimiter,
        _ operation: () async throws -> T
    ) async throws -> T {
        await limiter.acquire()
        do {
            try Task.checkCancellation()
            let value = try await operation()
            await limiter.release()
            return value
        } catch {
            await limiter.release()
            throw error
        }
    }

    /// The ship name the accounts could not provide, once per ship and battle.
    ///
    /// It is only asked for once every row of that ship has settled without a
    /// name, so a name another row is about to answer never costs a request.
    private func fillShipNameIfNeeded(
        shipID: Int,
        server: GameServer,
        layerOne: RequestLimiter
    ) async {
        guard !Task.isCancelled else { return }
        let rows = visibleRows.filter { !$0.isBot && $0.shipId == shipID }
        guard !rows.isEmpty,
              rows.allSatisfy({ $0.ship == nil }),
              rows.allSatisfy({ $0.shipLoad != .loading })
        else { return }

        do {
            guard let ship = try await resolveShipName(
                shipID: shipID,
                server: server,
                limiter: layerOne
            ) else { return }
            guard !Task.isCancelled else { return }
            applyShipName(ship, shipID: shipID)
        } catch {
            // The row keeps the "unknown ship" label; nothing else changes.
        }
    }

    private func resolveShipName(
        shipID: Int,
        server: GameServer,
        limiter: RequestLimiter
    ) async throws -> ShipInfo? {
        if let lookup = shipNameLookups[shipID] { return try await lookup.value }
        try Task.checkCancellation()
        let client = client
        let lookup = Task {
            await limiter.acquire()
            do {
                let ship = try await client.arenaShipInfo(shipID: shipID, server: server)
                await limiter.release()
                return ship
            } catch {
                await limiter.release()
                throw error
            }
        }
        shipNameLookups[shipID] = lookup
        return try await lookup.value
    }

    private func applyShipName(_ ship: ShipInfo, shipID: Int) {
        for index in allies.indices
        where allies[index].shipId == shipID && allies[index].ship == nil {
            allies[index].ship = ship
        }
        for index in enemies.indices
        where enemies[index].shipId == shipID && enemies[index].ship == nil {
            enemies[index].ship = ship
        }
    }

    /// The player's overall numbers, once per account and battle, shared by
    /// every row of that account.
    private func resolvePlayer(
        accountID: Int,
        server: GameServer,
        mode: BattleMode,
        limiter: RequestLimiter
    ) async throws -> ArenaPlayerReport {
        if let lookup = playerLookups[accountID] { return try await lookup.value }
        try Task.checkCancellation()
        let client = client
        let lookup = Task {
            await limiter.acquire()
            do {
                let report = try await client.arenaPlayerInfo(
                    accountID: accountID,
                    server: server,
                    mode: mode
                )
                await limiter.release()
                return report
            } catch {
                await limiter.release()
                throw error
            }
        }
        playerLookups[accountID] = lookup
        return try await lookup.value
    }

    /// The envelope code the service answers with for an account that hides
    /// its battle records ("账号…隐藏了战绩!"), on both `ship/info` and `info2`.
    private static let hiddenStatsCode = 541

    /// Maps an API failure to what the row shows.
    private static func rowLoad(for error: any Error) -> ArenaRowLoad {
        guard let error = error as? YuyukoAPIError else { return .failed }
        switch error {
        case .notFound:
            return .noStats
        case .api(let code, _) where code == hiddenStatsCode || code == 401 || code == 403:
            return .hidden
        case .badStatus(let code) where code == 401 || code == 403:
            return .hidden
        default:
            return .failed
        }
    }

    // MARK: - Row updates

    /// The rows the page shows. Co-op keeps the enemy rows in state (the file
    /// still lists them) but hides them, so they are skipped by the requests
    /// and the encyclopedia pass.
    private var visibleRows: [ArenaRow] {
        allies + (ArenaInfo.hidesEnemyTeam(match?.mode) ? [] : enemies)
    }

    /// Applies `transform` to the rows with these ids. Every caller checks
    /// `Task.isCancelled` right before: the enrichment task of a finished
    /// battle is cancelled, and everything it started is cancelled with it.
    private func updateRows(_ ids: [Int], _ transform: (inout ArenaRow) -> Void) {
        guard !ids.isEmpty else { return }
        let wanted = Set(ids)
        for index in allies.indices where wanted.contains(allies[index].id) {
            transform(&allies[index])
        }
        for index in enemies.indices where wanted.contains(enemies[index].id) {
            transform(&enemies[index])
        }
    }

}

/// Caps how many requests of one layer run at once.
///
/// A released permit is handed straight to the next waiter, so a finishing
/// request frees its slot for exactly one more.
private actor RequestLimiter {
    private let limit: Int
    private var inFlight = 0
    private var waiters: [CheckedContinuation<Void, Never>] = []

    init(_ limit: Int) {
        self.limit = limit
    }

    func acquire() async {
        if inFlight < limit {
            inFlight += 1
            return
        }
        await withCheckedContinuation { waiters.append($0) }
    }

    func release() {
        if waiters.isEmpty {
            inFlight -= 1
        } else {
            waiters.removeFirst().resume()
        }
    }
}
