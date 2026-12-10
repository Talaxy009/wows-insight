import Foundation

enum YuyukoAPIError: LocalizedError, Sendable {
    case invalidURL
    case badStatus(Int)
    case network(String)
    case notFound
    case api(code: Int, message: String?)
    case missingData
    case decoding(String)

    var errorDescription: String? {
        switch self {
        case .invalidURL:
            L10n.Error.invalidURL
        case .badStatus(let code):
            L10n.Error.httpStatus(String(code))
        case .network(let message):
            message.isEmpty ? L10n.Error.unknown : message
        case .notFound:
            L10n.Error.notFound
        case .api(let code, let message):
            if let message, !message.isEmpty {
                message
            } else {
                L10n.Error.api(String(code))
            }
        case .missingData:
            L10n.Error.missingData
        case .decoding(let message):
            L10n.Error.decoding(message)
        }
    }
}

/// A small async/await wrapper around the Yuyuko World of Warships API
/// (https://v3-api.wows.shinoaki.com/v3/index.html).
///
/// Only `/public/*` endpoints are used, so no credentials are involved.
struct YuyukoClient: Sendable {
    private let language: ShipNameLanguage

    private let session: URLSession

    init(
        language: ShipNameLanguage = AppConfig.shared.shipNameLanguage,
        session: URLSession = YuyukoClient.defaultSession
    ) {
        self.language = language
        self.session = session
    }

    /// Waits for a connection instead of failing at once, and never serves a
    /// cached body: the screens must always show the current totals.
    private static let defaultSession: URLSession = {
        let configuration = URLSessionConfiguration.default
        configuration.waitsForConnectivity = true
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.urlCache = nil
        return URLSession(configuration: configuration)
    }()

    // MARK: - Endpoints

    /// Fuzzy nickname lookup. The China realm only supports an exact match.
    func searchPlayers(query: String, server: GameServer) async throws -> [PlayerSummary] {
        let users = try await searchUsers(
            query: query,
            server: server,
            one: server.usesExactSearch,
            limit: Constants.searchLimit
        )
        return users.map { PlayerSummary(accountId: $0.accountId, nickname: $0.userName) }
    }

    /// Account details plus the totals and rating of every battle type.
    func accountInfo(accountID: Int, server: GameServer) async throws -> AccountOverview {
        let data: YuyukoUserInfoData = try await get(
            path: "public/wows/account/user/info2",
            query: Self.accountQuery(accountID: accountID, server: server)
        )

        guard let user = data.userInfo, let name = user.userName else {
            throw YuyukoAPIError.notFound
        }

        let account = AccountInfo(
            accountId: user.accountId ?? accountID,
            nickname: name,
            createdAt: user.accountCreateTime,
            lastBattleTime: data.lastBattleTime,
            dogTagURL: user.dogTag.flatMap(URL.init(string:)),
            clanName: user.clanInfo?.displayName
        )

        return AccountOverview(
            account: account,
            modes: data.battleTypeInfo?.modeStats ?? [:],
            shipTypes: (data.shipTypeInfo ?? [:]).categories { .shipType($0) },
            tiers: (data.levelInfo ?? [:]).categories { Int($0).map(CategoryKey.tier) }
        )
    }

    /// The daily records of the player, oldest first.
    ///
    /// The service only keeps records for accounts it has already been asked
    /// about, and answers `412` when there are none; every failure means "no
    /// trend to draw" here, so the player page still loads without the chart.
    func recentDays(accountID: Int, server: GameServer) async -> [DailyStats] {
        let data: YuyukoRecentDaysData
        do {
            data = try await get(
                path: "public/wows/account/day/list/info",
                query: Self.accountQuery(accountID: accountID, server: server)
            )
        } catch {
            return []
        }

        let calendar = Calendar.current
        return (data.recentInfo ?? [])
            .compactMap { entry -> DailyStats? in
                guard let timestamp = entry.recordTime, timestamp > 0 else { return nil }
                let date = Date(timeIntervalSince1970: TimeInterval(timestamp) / 1000)
                return DailyStats(
                    recordedAt: date,
                    day: calendar.startOfDay(for: date),
                    modes: entry.battleTypeInfoList?.modeStats ?? [:]
                )
            }
            .sorted { $0.recordedAt < $1.recordedAt }
    }

    /// Per-ship statistics, including the metadata and the totals of every
    /// battle type the ship was played in.
    func shipStats(accountID: Int, server: GameServer) async throws -> [ShipStat] {
        let data: YuyukoShipListData = try await get(
            path: "public/wows/account/ship/info/list",
            query: Self.accountQuery(accountID: accountID, server: server)
        )

        return (data.shipInfo ?? []).compactMap { entry in
            guard let meta = entry.shipInfo, let shipId = meta.shipId else { return nil }
            return ShipStat(
                ship: meta.shipInfo(language: language, server: server, fallbackID: shipId),
                modes: entry.typeInfo?.modeStats ?? [:]
            )
        }
    }

    // MARK: - Arena page

    /// First layer: this ship of this player, in the battle type of the match.
    ///
    /// A player who never played the ship gets HTTP 200 with envelope `code
    /// 404`; that is not an error but "no stats", and the caller then asks the
    /// encyclopedia for the ship name.
    func arenaShipInfo(
        accountID: Int,
        shipID: Int,
        server: GameServer,
        mode: BattleMode
    ) async throws -> ArenaShipReport {
        let data: YuyukoShipInfoData
        do {
            data = try await get(
                path: "public/wows/account/ship/info",
                query: Self.accountQuery(accountID: accountID, server: server)
                    + [URLQueryItem(name: "shipId", value: String(shipID))]
            )
        } catch YuyukoAPIError.notFound {
            return .noStats
        }

        let summary = data.typeInfo?[mode.rawValue]
        let block = summary?.stats
        // `battle` is optional: absent means "unknown", only an explicit
        // `false` (or a missing block) means there is nothing to show.
        let hasStats = (summary?.battle ?? true) && block != nil
        let stats = BattleStats(block: block)
        let nickname = data.userInfo?.userName?.trimmingCharacters(in: .whitespaces)
        let isHidden = data.userInfo != nil && (nickname?.isEmpty ?? true)

        let ship = data.shipInfo.flatMap { meta in
            meta.hasName ? meta.shipInfo(language: language, server: server, fallbackID: shipID) : nil
        }

        return ArenaShipReport(
            nickname: nickname?.isEmpty == false ? nickname : nil,
            clanTag: data.userInfo?.clanInfo?.displayTag,
            ship: ship,
            hasStats: hasStats,
            rating: hasStats ? (summary?.prInfo?.playerRating ?? .unknown) : .unknown,
            battles: hasStats ? stats.battleCount : 0,
            winRate: hasStats ? stats.winRate : 0,
            isHidden: isHidden
        )
    }

    /// Second layer: the player's overall numbers in the battle type of the
    /// match, reusing the player page's `account/user/info2` request.
    func arenaPlayerInfo(
        accountID: Int,
        server: GameServer,
        mode: BattleMode
    ) async throws -> ArenaPlayerReport {
        do {
            let stats = try await accountInfo(accountID: accountID, server: server).modes[mode]
            return ArenaPlayerReport(
                rating: stats?.rating ?? .unknown,
                hasStats: stats != nil,
                isHidden: false
            )
        } catch YuyukoAPIError.notFound {
            // `info2` answers without a user name for an account without
            // public records; that is "hidden", not "failed".
            return .hidden
        }
    }

    /// The ship name for a ship the player has no records on; `nil` when the
    /// answer names no ship, and the row keeps the "unknown ship" label.
    func arenaShipInfo(shipID: Int, server: GameServer) async throws -> ShipInfo? {
        let meta: YuyukoShipMeta = try await get(
            path: "public/wows/encyclopedia/ship/info",
            query: [URLQueryItem(name: "shipId", value: String(shipID))]
        )
        return meta.hasName ? meta.shipInfo(language: language, server: server, fallbackID: shipID) : nil
    }

    /// The Wargaming account behind a nickname from the game file.
    ///
    /// `vehicles[].id` of `tempArenaInfo.json` is an in-battle entity id, not
    /// an account id, so the account has to be found by name. The exact-match
    /// search is used on every realm; `nil` means nobody has that name (or the
    /// name cannot be searched at all).
    func arenaAccountID(nickname: String, server: GameServer) async throws -> Int? {
        let name = nickname.trimmed
        // The service rejects names outside 2...50 characters.
        guard (2...50).contains(name.count) else { return nil }

        let users = try await searchUsers(
            query: name,
            server: server,
            one: true,
            limit: Constants.arenaSearchLimit
        )
        let exact = users.first { $0.userName.caseInsensitiveCompare(name) == .orderedSame }
        return (exact ?? users.first)?.accountId
    }

    /// An exact-match search answers "nobody" as 404 or `code 540` instead of
    /// an empty list; a fuzzy one only as 404.
    private func searchUsers(
        query: String,
        server: GameServer,
        one: Bool,
        limit: Int
    ) async throws -> [YuyukoSearchUser] {
        struct Body: Encodable {
            let userName: String
            let one: Bool
            let limit: Int
        }

        do {
            return try await post(
                path: "public/wows/account/search/\(server.rawValue)/user",
                body: Body(userName: query, one: one, limit: limit)
            )
        } catch YuyukoAPIError.notFound {
            return []
        } catch YuyukoAPIError.api(code: 540, _) where one {
            // The upstream reports a name it cannot match as HTTP 400.
            return []
        }
    }

    // MARK: - Transport

    private enum Constants {
        static let baseURL = "https://v3-api.wows.shinoaki.com"
        /// Cold players make the service fetch from Wargaming, which takes 6–8 s.
        static let timeout: TimeInterval = 30
        /// Documented as required, and used by the service to tell clients apart.
        static let clientType = "APP;WoWsInsight;1.0"
        static let searchLimit = 25
        /// The arena page searches exact names, so a handful of results is plenty.
        static let arenaSearchLimit = 5
    }

    private static func accountQuery(accountID: Int, server: GameServer) -> [URLQueryItem] {
        [
            URLQueryItem(name: "server", value: server.rawValue),
            URLQueryItem(name: "accountId", value: String(accountID)),
        ]
    }

    private func get<Payload: Decodable>(
        path: String,
        query: [URLQueryItem]
    ) async throws -> Payload {
        try await send(path: path, query: query, body: nil)
    }

    private func post<Payload: Decodable, Body: Encodable>(
        path: String,
        body: Body
    ) async throws -> Payload {
        let data = try JSONEncoder().encode(body)
        return try await send(path: path, query: [], body: data)
    }

    private func send<Payload: Decodable>(
        path: String,
        query: [URLQueryItem],
        body: Data?
    ) async throws -> Payload {
        let data = try await perform(path: path, query: query, body: body)
        do {
            let envelope = try JSONDecoder().decode(YuyukoEnvelope<Payload>.self, from: data)
            switch envelope.code {
            case 200:
                guard let payload = envelope.data else {
                    throw YuyukoAPIError.missingData
                }
                return payload
            case 404, 405:
                throw YuyukoAPIError.notFound
            default:
                throw YuyukoAPIError.api(code: envelope.code, message: envelope.message)
            }
        } catch let error as YuyukoAPIError {
            throw error
        } catch {
            throw YuyukoAPIError.decoding(error.localizedDescription)
        }
    }

    private func perform(path: String, query: [URLQueryItem], body: Data?) async throws -> Data {
        var components = URLComponents(string: Constants.baseURL)
        components?.path = "/" + path
        components?.queryItems = query.isEmpty ? nil : query

        guard let url = components?.url else {
            throw YuyukoAPIError.invalidURL
        }

        var request = URLRequest(url: url)
        request.timeoutInterval = Constants.timeout
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue(Constants.clientType, forHTTPHeaderField: "Yuyuko-Client-Type")

        if let body {
            request.httpMethod = "POST"
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }

        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: request)
        } catch let error as URLError where error.code == .cancelled {
            // `URLSession` reports a cancelled task as a `URLError`, but callers
            // (and SwiftUI's `.task`) treat cancellation as `CancellationError`.
            throw CancellationError()
        } catch let error as URLError {
            throw YuyukoAPIError.network(error.localizedDescription)
        }

        guard let http = response as? HTTPURLResponse else {
            throw YuyukoAPIError.badStatus(0)
        }
        switch http.statusCode {
        case 200..<300:
            return data
        case 404, 405:
            // The search endpoint answers 404/405 when nothing matches.
            throw YuyukoAPIError.notFound
        default:
            throw YuyukoAPIError.badStatus(http.statusCode)
        }
    }
}
