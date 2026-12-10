import Foundation

// MARK: - Wire format

/// One row of `vehicles[]` in `tempArenaInfo.json`.
///
/// The game may change the file's shape, so every field is optional and a value
/// of the wrong type is dropped instead of failing the whole decode: losing one
/// row is bad, losing the roster is worse.
struct ArenaVehicle: Sendable, Equatable {
    /// An in-battle entity id (64-bit), **not** a Wargaming account id.
    let id: Int?
    let name: String?
    let shipId: Int?
    /// `0` self / `1` ally / `2` enemy.
    let relation: Int?
}

/// The payload the PC bridge forwards verbatim from `tempArenaInfo.json`.
///
/// Unknown fields are ignored, missing fields are `nil`, and a field whose type
/// does not match is treated as missing, so a game update that renames or
/// reshapes one key cannot blank the whole roster.
struct ArenaInfo: Sendable, Equatable {
    let matchGroup: String?
    let mapDisplayName: String?
    let mapName: String?
    /// Opaque start time; shown verbatim because its format is unknown.
    let dateTime: String?
    let playerName: String?
    let vehicles: [ArenaVehicle]

    init(
        matchGroup: String? = nil,
        mapDisplayName: String? = nil,
        mapName: String? = nil,
        dateTime: String? = nil,
        playerName: String? = nil,
        vehicles: [ArenaVehicle] = []
    ) {
        self.matchGroup = matchGroup
        self.mapDisplayName = mapDisplayName
        self.mapName = mapName
        self.dateTime = dateTime
        self.playerName = playerName
        self.vehicles = vehicles
    }
}

extension ArenaInfo: Decodable {
    private enum CodingKeys: String, CodingKey {
        case matchGroup
        case mapDisplayName
        case mapName
        case dateTime
        case playerName
        case vehicles
    }

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        matchGroup = container.lenientString(.matchGroup)
        mapDisplayName = container.lenientString(.mapDisplayName)
        mapName = container.lenientString(.mapName)
        dateTime = container.lenientString(.dateTime)
        playerName = container.lenientString(.playerName)
        vehicles = (try? container.decode([LenientVehicle].self, forKey: .vehicles))?
            .map(\.vehicle) ?? []
    }

    /// A row that never throws: whatever is missing simply stays `nil`.
    private struct LenientVehicle: Decodable {
        let vehicle: ArenaVehicle

        private enum CodingKeys: String, CodingKey {
            case id
            case name
            case shipId
            case relation
        }

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            vehicle = ArenaVehicle(
                id: container.lenientInt(.id),
                name: container.lenientString(.name),
                shipId: container.lenientInt(.shipId),
                relation: container.lenientInt(.relation)
            )
        }
    }
}

private extension KeyedDecodingContainer {
    /// A string that also accepts numbers, so `"12"` is not a decoding error.
    func lenientString(_ key: Key) -> String? {
        guard contains(key) else { return nil }
        if let value = try? decode(String.self, forKey: key) { return value.trimmed }
        if let value = try? decode(Int.self, forKey: key) { return String(value) }
        if let value = try? decode(Double.self, forKey: key) { return String(value) }
        return nil
    }

    /// A 64-bit integer that also accepts a numeric string.
    func lenientInt(_ key: Key) -> Int? {
        guard contains(key) else { return nil }
        if let value = try? decode(Int.self, forKey: key) { return value }
        if let value = try? decode(String.self, forKey: key) {
            return Int(value.trimmingCharacters(in: .whitespaces))
        }
        if let value = try? decode(Double.self, forKey: key) { return Int(exactly: value) }
        return nil
    }
}

// MARK: - Client rules

/// Which side of the battle a row belongs to.
enum ArenaRelation: Int, Sendable, Equatable {
    /// The player running the game.
    case myself = 0
    case ally = 1
    case enemy = 2

    var isEnemy: Bool { self == .enemy }
}

/// One roster row as the screens consume it.
struct ArenaParticipant: Identifiable, Sendable, Equatable {
    /// The row's index in `vehicles[]`, which is stable for the whole battle
    /// and is what the UI keys rows by while stats arrive one by one.
    let id: Int
    /// `vehicles[].id`: an in-battle entity id, **not** a Wargaming account
    /// id (the real file carries ids that exist on no realm). It only keeps the
    /// battle fingerprint stable; the account is looked up by `name`.
    let entityId: Int
    let shipId: Int
    let relation: ArenaRelation
    /// Bots, malformed rows and rows without a searchable nickname are never queried.
    let isBot: Bool
    /// The nickname as written in the file; the API one replaces it later.
    let name: String?
}

/// The battle the bridge reported, already reduced to what the page shows.
struct ArenaMatch: Sendable, Equatable {
    /// `dateTime` + `matchGroup` + the ordered `(id, shipId, relation)` list.
    /// A different fingerprint means a new battle.
    let fingerprint: String
    let mapName: String?
    /// `nil` when `matchGroup` maps to no known battle type: stats are then
    /// fetched as random battles, but the page must not claim a mode.
    let mode: BattleMode?
    /// `dateTime` verbatim, or the file's modification time in local time.
    let startedText: String?
    /// The game is not running, or the file is older than 15 minutes.
    let isPreviousBattle: Bool
    /// At most 12 rows per side, in file order.
    let allies: [ArenaParticipant]
    let enemies: [ArenaParticipant]
}

extension ArenaInfo {
    /// Rows per side the page shows.
    static let maxRowsPerSide = 12

    /// A roster is only stale once the file has not changed for this long.
    static let previousBattleAge: TimeInterval = 15 * 60

    /// Applies the client rules of the bridge skill: relation defaults, side
    /// partitioning, bot detection, battle identity and "previous battle".
    func match(gameRunning: Bool, arenaModifiedAt: Date?, now: Date = .now) -> ArenaMatch {
        let rows = vehicles.enumerated().map { index, vehicle -> ArenaParticipant in
            let entityId = vehicle.id ?? 0
            let shipId = vehicle.shipId ?? 0
            let name = vehicle.name?.trimmed.nilIfEmpty
            return ArenaParticipant(
                id: index,
                entityId: entityId,
                shipId: shipId,
                relation: Self.relation(of: vehicle, playerName: playerName),
                isBot: entityId <= 0 || shipId < Self.minQueryableShipID || name == nil
                    || Self.isBotName(name),
                name: name
            )
        }

        let isStale = arenaModifiedAt.map { now.timeIntervalSince($0) > Self.previousBattleAge } ?? false

        return ArenaMatch(
            fingerprint: fingerprint(rows),
            mapName: (mapDisplayName?.trimmed.nilIfEmpty) ?? (mapName?.trimmed.nilIfEmpty),
            mode: Self.battleMode(for: matchGroup),
            startedText: (dateTime?.trimmed.nilIfEmpty) ?? arenaModifiedAt.map(Self.localTime),
            isPreviousBattle: !gameRunning || isStale,
            allies: Array(rows.filter { !$0.relation.isEnemy }.prefix(Self.maxRowsPerSide)),
            enemies: Array(rows.filter(\.relation.isEnemy).prefix(Self.maxRowsPerSide))
        )
    }

    /// The battle type whose numbers the arena rows show.
    ///
    /// The service keys the numbers by `PVP` (random battles) and `RANK_SOLO`
    /// (ranked); there is no `ALL` / overall bucket. Ranked uses `RANK_SOLO`;
    /// random and every other mode use `PVP`.
    static func statsMode(for mode: BattleMode?) -> BattleMode {
        switch mode {
        case .ranked, .rankedSolo, .rankedDiv2, .rankedDiv3: .rankedSolo
        default: .pvp
        }
    }

    /// Whether the summary should note that the numbers are random-battle numbers:
    /// true for every mode outside the random and current-ranked families (co-op,
    /// operations, clan, brawl, old ranked and an unknown mode).
    static func showsRandomStatsNote(_ mode: BattleMode?) -> Bool {
        guard let mode else { return true }
        switch mode {
        case .pvp, .pvpSolo, .pvpDiv2, .pvpDiv3,
             .ranked, .rankedSolo, .rankedDiv2, .rankedDiv3:
            return false
        default:
            return true
        }
    }

    /// Co-op ("联合作战") fights the player's team against bots, so the enemy half
    /// of the file is only AI names: the page shows the player's side and hides
    /// the enemy section, and no request is made for those rows. An unknown
    /// `matchGroup` is not hidden — it might be any mode.
    static func hidesEnemyTeam(_ mode: BattleMode?) -> Bool {
        switch mode {
        case .coop, .coopSolo, .coopDiv2, .coopDiv3: true
        default: false
        }
    }

    /// Below this the API answers `code 400`; bots use such IDs.
    static let minQueryableShipID = 1000

    /// The game names co-op bots `:Name:` (colons around the name) and gives
    /// them real ship IDs, so the ID alone does not tell them from players; the
    /// API rejects such names as invalid.
    static func isBotName(_ name: String?) -> Bool {
        guard let name else { return false }
        return name.count > 2 && name.hasPrefix(":") && name.hasSuffix(":")
    }

    private static func relation(of vehicle: ArenaVehicle, playerName: String?) -> ArenaRelation {
        switch vehicle.relation {
        case 0: return .myself
        case 2: return .enemy
        case 1: return .ally
        default:
            // Missing relation: the row whose nickname is the player's own is
            // the player, everything else fights on the same side.
            let own = playerName?.trimmed
            if let name = vehicle.name?.trimmed, let own, !own.isEmpty, name == own {
                return .myself
            }
            return .ally
        }
    }

    private func fingerprint(_ rows: [ArenaParticipant]) -> String {
        let list = rows
            .map { "\($0.entityId).\($0.shipId).\($0.relation.rawValue)" }
            .joined(separator: ",")
        return [dateTime ?? "", matchGroup ?? "", list].joined(separator: "|")
    }

    private static func localTime(_ date: Date) -> String {
        date.formatted(date: .abbreviated, time: .shortened)
    }

    /// `matchGroup` → `BattleMode`. Unknown codes map to `nil` so the page
    /// fetches random-battle numbers without naming a battle type.
    ///
    /// The table is the one Android uses (`ArenaModes`), so both clients map
    /// the same file to the same battle type.
    static func battleMode(for matchGroup: String?) -> BattleMode? {
        guard let normalized = normalize(matchGroup) else { return nil }
        return modeAliases[normalized]
    }

    /// Upper-cased letters and digits only, `nil` when nothing is left.
    private static func normalize(_ value: String?) -> String? {
        guard let value else { return nil }
        let normalized = value.uppercased().filter { $0.isLetter || $0.isNumber }
        return normalized.isEmpty ? nil : normalized
    }

    private static let modeAliases: [String: BattleMode] = {
        var aliases: [String: BattleMode] = [:]
        // The API codes themselves, so a `matchGroup` that already uses one works.
        for mode in BattleMode.allCases {
            aliases[normalize(mode.rawValue) ?? mode.rawValue] = mode
        }
        // Names the game client writes into the file.
        aliases["RANDOM"] = .pvp
        aliases["RANDOMBATTLE"] = .pvp
        aliases["RANKED"] = .ranked
        aliases["RANKEDSOLO"] = .rankedSolo
        aliases["RANKEDDIV2"] = .rankedDiv2
        aliases["RANKEDDIV3"] = .rankedDiv3
        aliases["RANKEDOLD"] = .rankedOld
        aliases["RANKEDOLDSOLO"] = .rankedOldSolo
        aliases["RANKEDOLDDIV2"] = .rankedOldDiv2
        aliases["RANKEDOLDDIV3"] = .rankedOldDiv3
        aliases["CLANBATTLES"] = .clan
        aliases["OPERATIONS"] = .operations
        aliases["OPERATION"] = .operations
        aliases["COOP"] = .coop
        // What the game writes for the co-op mode (real file).
        aliases["COOPERATIVE"] = .coop
        aliases["COOPSOLO"] = .coopSolo
        aliases["COOPDIV2"] = .coopDiv2
        aliases["COOPDIV3"] = .coopDiv3
        aliases["RATINGSOLO"] = .ratingSolo
        aliases["RATINGDIV"] = .ratingDiv
        return aliases
    }()
}
