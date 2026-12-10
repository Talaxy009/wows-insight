import Foundation

// MARK: - Envelope

/// Every Yuyuko endpoint answers with the same envelope.
struct YuyukoEnvelope<Payload: Decodable>: Decodable {
    let code: Int
    let message: String?
    let data: Payload?
}

// MARK: - Account search

struct YuyukoSearchUser: Decodable, Sendable {
    let accountId: Int
    let userName: String
}

// MARK: - Account overview

struct YuyukoUserInfoData: Decodable, Sendable {
    let userInfo: YuyukoUserDetail?
    let battleTypeInfo: [String: YuyukoModeSummary]?
    /// Keyed by ship type code (`Cruiser`, …), then by battle type.
    let shipTypeInfo: [String: [String: YuyukoModeSummary]]?
    /// Keyed by tier (`"1"` … `"11"`), then by battle type.
    let levelInfo: [String: [String: YuyukoModeSummary]]?
    let lastBattleTime: Int?
}

// MARK: - Recently recorded days

struct YuyukoRecentDaysData: Decodable, Sendable {
    let recentInfo: [YuyukoRecentDay]?
}

struct YuyukoRecentDay: Decodable, Sendable {
    /// Milliseconds since the epoch, when the record was taken.
    let recordTime: Int?
    let battleTypeInfoList: [String: YuyukoModeSummary]?
}

struct YuyukoUserDetail: Decodable, Sendable {
    let accountId: Int?
    let userName: String?
    let accountCreateTime: Int?
    /// Absolute URL of the in-game dog tag image.
    let dogTag: String?
    /// Blank strings when the account is not in a clan.
    let clanInfo: YuyukoClanInfo?
}

struct YuyukoClanInfo: Decodable, Sendable {
    let tag: String?
    let name: String?

    /// "[TAG] Name", or whichever part is present; `nil` without a clan.
    var displayName: String? {
        let tag = tag?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let name = name?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        switch (tag.isEmpty, name.isEmpty) {
        case (false, false): return "[\(tag)] \(name)"
        case (true, false): return name
        case (false, true): return "[\(tag)]"
        case (true, true): return nil
        }
    }

    /// "[TAG]" alone, for places too narrow for the full name (the arena
    /// roster); `nil` when the clan has no tag.
    var displayTag: String? {
        let tag = tag?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return tag.isEmpty ? nil : "[\(tag)]"
    }
}

struct YuyukoModeSummary: Decodable, Sendable {
    let prInfo: YuyukoRating?
    /// `account/user/info2` nests the totals under `shipInfo`.
    let shipInfo: YuyukoStatsBlock?
    /// `account/ship/info/list` nests the totals under `battleInfo`.
    let battleInfo: YuyukoStatsBlock?
    /// `account/ship/info` flags a battle type without data. Optional: a
    /// missing flag means "unknown", not "no data".
    let battle: Bool?

    var stats: YuyukoStatsBlock? { battleInfo ?? shipInfo }
}

// MARK: - Single ship of one account (arena page)

/// `account/ship/info`: the light request the arena page sends per row.
///
/// The endpoint answers HTTP 200 with envelope `code 404` when the player
/// never played the ship, in which case neither `shipInfo` nor `userInfo` is
/// present and the caller falls back to the encyclopedia.
struct YuyukoShipInfoData: Decodable, Sendable {
    let userInfo: YuyukoUserDetail?
    let shipInfo: YuyukoShipMeta?
    let typeInfo: [String: YuyukoModeSummary]?
}

// MARK: - Per-ship statistics

struct YuyukoShipListData: Decodable, Sendable {
    let userInfo: YuyukoUserDetail?
    let shipInfo: [YuyukoShipEntry]?
}

struct YuyukoShipEntry: Decodable, Sendable {
    let shipInfo: YuyukoShipMeta?
    let typeInfo: [String: YuyukoModeSummary]?
}

struct YuyukoShipMeta: Decodable, Sendable {
    /// Optional like every DTO field; callers pass the ID they asked for.
    let shipId: Int?
    let nameCn: String?
    let nameCn360: String?
    let nameEnglish: String?
    let level: Int?
    let shipType: String?
    let country: String?
    let imgSmall: String?

    /// Every field is optional, so any JSON object decodes; this tells a real
    /// ship record from an object of some other shape.
    var hasName: Bool {
        nameCn != nil || nameCn360 != nil || nameEnglish != nil
    }
}

// MARK: - Shared numbers

struct YuyukoRating: Decodable, Sendable {
    /// `0` means "not rated yet"; higher values are rating tiers.
    let code: Int?
    let value: Int?
    let name: String?
}

struct YuyukoStatsBlock: Decodable, Sendable {
    let battleInfo: YuyukoTotals?
    let fragsInfo: YuyukoFrags?
    let maxInfo: YuyukoMax?
    let hitRatioInfo: YuyukoHitRatio?
    let lastBattleTime: Int?
}

struct YuyukoTotals: Decodable, Sendable {
    let battle: Int?
    let wins: Int?
    let losses: Int?
    let survived: Int?
    let winAndSurvived: Int?
    let xp: Int?
    let damageDealt: Int?
    let scoutingDamage: Int?
    let shipsSpotted: Int?
    let planesKilled: Int?
    let artAgro: Int?
}

struct YuyukoFrags: Decodable, Sendable {
    let frags: Int?
}

struct YuyukoHitRatio: Decodable, Sendable {
    let ratioMain: Double?
}

struct YuyukoMax: Decodable, Sendable {
    let maxFrags: YuyukoMaxValue?
    let maxDamageDealt: YuyukoMaxValue?
    let maxScoutingDamage: YuyukoMaxValue?
    let maxPlanesKilled: YuyukoMaxValue?
    let maxShipsSpotted: YuyukoMaxValue?
    let maxTotalAgro: YuyukoMaxValue?
    let maxXp: YuyukoMaxValue?
}

struct YuyukoMaxValue: Decodable, Sendable {
    let shipId: Int?
    let value: Int?
}

// MARK: - Mapping

extension YuyukoRating {
    var playerRating: PlayerRating {
        guard let code, code != 0, let value, value > 0 else { return .unknown }
        return PlayerRating(value: value)
    }
}

extension Dictionary where Key == String, Value == YuyukoModeSummary {
    /// The battle types the app can name and that carry a stats block.
    var modeStats: [BattleMode: ModeStats] {
        reduce(into: [BattleMode: ModeStats]()) { modes, entry in
            guard let mode = BattleMode(rawValue: entry.key), let block = entry.value.stats else {
                return
            }
            modes[mode] = ModeStats(
                stats: BattleStats(block: block),
                rating: entry.value.prInfo?.playerRating ?? .unknown,
                lastBattleTime: block.lastBattleTime
            )
        }
    }
}

/// `shipTypeInfo` and `levelInfo` nest the same battle-type summary one level
/// deeper, keyed by the category the chart groups by.
extension Dictionary where Key == String, Value == [String: YuyukoModeSummary] {
    /// Only categories that were actually played, so the chart never draws an
    /// empty bar.
    func categories(key: (String) -> CategoryKey?) -> [CategoryStats] {
        compactMap { name, modes -> CategoryStats? in
            guard let key = key(name) else { return nil }
            let stats = modes.modeStats
            guard stats.values.contains(where: { $0.stats.battleCount > 0 }) else { return nil }
            return CategoryStats(key: key, modes: stats)
        }
    }
}

extension BattleStats {
    /// Fills every missing number with zero so the screens never have to check,
    /// and collects the best battles into one dictionary.
    init(block: YuyukoStatsBlock?) {
        let totals = block?.battleInfo
        let best = block?.maxInfo

        var records: [BattleRecordKind: BattleRecordValue] = [:]
        func add(_ kind: BattleRecordKind, _ entry: YuyukoMaxValue?) {
            guard let entry, let value = entry.value else { return }
            records[kind] = BattleRecordValue(value: value, shipId: entry.shipId)
        }
        add(.maxDamage, best?.maxDamageDealt)
        add(.maxFrags, best?.maxFrags)
        add(.maxXp, best?.maxXp)
        add(.maxPlanes, best?.maxPlanesKilled)
        add(.maxSpotted, best?.maxShipsSpotted)
        add(.maxAgro, best?.maxTotalAgro)
        add(.maxScouting, best?.maxScoutingDamage)

        self.init(
            battleCount: totals?.battle ?? 0,
            winCount: totals?.wins ?? 0,
            lossCount: totals?.losses ?? 0,
            survivedCount: totals?.survived ?? 0,
            survivedWinCount: totals?.winAndSurvived ?? 0,
            damage: totals?.damageDealt ?? 0,
            scoutingDamage: totals?.scoutingDamage ?? 0,
            fragCount: block?.fragsInfo?.frags ?? 0,
            experience: totals?.xp ?? 0,
            planesDestroyed: totals?.planesKilled ?? 0,
            spottedCount: totals?.shipsSpotted ?? 0,
            potentialDamage: totals?.artAgro ?? 0,
            hitRate: block?.hitRatioInfo?.ratioMain ?? 0,
            records: records
        )
    }
}

extension YuyukoShipMeta {
    /// Picks the localized name. Chinese players on the China realm see the
    /// 360 translation, everyone else the WG one.
    func name(language: ShipNameLanguage, server: GameServer, fallbackID: Int = 0) -> String {
        func first(_ candidates: [String?]) -> String? {
            candidates.compactMap { $0 }.first { !$0.isEmpty }
        }

        let chinese = server == .cn
            ? first([nameCn360, nameCn, nameEnglish])
            : first([nameCn, nameCn360, nameEnglish])
        let english = first([nameEnglish, nameCn, nameCn360])

        let resolved = language == .chinese ? chinese : english
        return resolved ?? L10n.Ship.unknownShip(String(shipId ?? fallbackID))
    }

    func shipInfo(language: ShipNameLanguage, server: GameServer, fallbackID: Int = 0) -> ShipInfo {
        let id = shipId ?? fallbackID
        return ShipInfo(
            shipId: id,
            name: name(language: language, server: server, fallbackID: id),
            tier: level ?? 0,
            type: shipType ?? "",
            nation: ShipNation(apiName: country),
            imageURLString: imgSmall
        )
    }
}

// MARK: - Arena page

/// What one `account/ship/info` answer means for an arena row.
struct ArenaShipReport: Sendable {
    /// The API nickname; the roster keeps the one from the game file until this
    /// arrives.
    let nickname: String?
    /// The clan's abbreviation, "[TAG]"; the roster shows no full name.
    let clanTag: String?
    /// `nil` when the player never played the ship, so the name has to come
    /// from the encyclopedia.
    let ship: ShipInfo?
    /// `false` when the player never played the ship, or has no data in the
    /// battle type of the current match.
    let hasStats: Bool
    let rating: PlayerRating
    let battles: Int
    let winRate: Double
    /// The account is known but carries no name, which is how an account
    /// without public records answers.
    let isHidden: Bool

    static let noStats = ArenaShipReport(
        nickname: nil,
        clanTag: nil,
        ship: nil,
        hasStats: false,
        rating: .unknown,
        battles: 0,
        winRate: 0,
        isHidden: false
    )
}

/// What one `account/user/info2` answer means for an arena row.
struct ArenaPlayerReport: Sendable {
    let rating: PlayerRating
    /// `false` when the account has no numbers in the battle type of the match.
    let hasStats: Bool
    /// `info2` answers without a user name for an account without public
    /// records; that is "hidden", not "failed".
    let isHidden: Bool

    static let hidden = ArenaPlayerReport(rating: .unknown, hasStats: false, isHidden: true)
}
