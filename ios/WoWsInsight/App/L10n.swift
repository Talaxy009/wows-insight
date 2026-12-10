import Foundation

/// Every user-facing string in the app.
///
/// Design notes:
/// - Keys are stable semantic identifiers (for example `player.stats.winRate`),
///   not English sentences. Renaming an English label does not break a
///   translation.
/// - `Localizable.xcstrings` is the only place the text lives, English
///   included; this file declares nothing but the keys, so a label never has to
///   be edited twice. The home-screen app name lives in `InfoPlist.xcstrings`.
/// - A key that is missing from the catalog is rendered as the key itself,
///   which makes the omission obvious instead of silently falling back.
/// - `String(localized:)` automatically follows the system language. There is
///   deliberately no in-app language picker. Unsupported languages fall back to
///   English, the development language.
/// - To add a language, translate both string catalogs. If the Wargaming API
///   also supports that language for ship names, extend
///   `AppConfig.shipNameLanguage`.
enum L10n {
    fileprivate static func text(_ key: String.LocalizationValue) -> String {
        String(localized: key)
    }

    fileprivate static func format(
        _ key: String.LocalizationValue,
        _ arguments: CVarArg...
    ) -> String {
        String(format: String(localized: key), arguments: arguments)
    }

    // MARK: - General

    enum App {
        /// Navigation title and generic app name.
        static var title: String { L10n.text("app.title") }
    }

    enum Common {
        static var done: String { L10n.text("common.done") }
        static var retry: String { L10n.text("common.retry") }
        static var cancel: String { L10n.text("common.cancel") }
    }

    /// Labels of the bottom tab bar.
    enum Tab {
        static var search: String { L10n.text("tab.search") }
        static var arena: String { L10n.text("tab.arena") }
    }

    enum Server {
        static func name(for server: GameServer) -> String {
            switch server {
            case .ru: L10n.text("server.ru")
            case .eu: L10n.text("server.eu")
            case .na: L10n.text("server.na")
            case .asia: L10n.text("server.asia")
            case .cn: L10n.text("server.cn")
            }
        }
    }

    // MARK: - Search

    enum Search {
        static var prompt: String { L10n.text("search.prompt") }
        static var emptyTitle: String { L10n.text("search.empty.title") }
        static var emptyMessage: String { L10n.text("search.empty.message") }
        static var errorTitle: String { L10n.text("search.error.title") }
        static var searching: String { L10n.text("search.searching") }
        static var favoritesHeader: String { L10n.text("search.favorites.header") }
        static var favoriteAdd: String { L10n.text("search.favorite.add") }
        static var favoriteRemove: String { L10n.text("search.favorite.remove") }

        // MARK: - Import / export

        static var transferMenu: String { L10n.text("search.transfer.menu") }
        static var importFavorites: String { L10n.text("search.import") }
        static var exportFavorites: String { L10n.text("search.export") }
        static var exportPreview: String { L10n.text("search.export.preview") }
        static var importDoneTitle: String { L10n.text("search.import.done.title") }
        static var importFailedTitle: String { L10n.text("search.import.failed.title") }
        static var importFailedMessage: String { L10n.text("search.import.failed.message") }

        /// Alert body when the document picker itself fails; `%@` is the
        /// system error, kept visible so the reason is not hidden.
        static func importFailedPickerMessage(_ reason: String) -> String {
            L10n.format("search.import.failed.picker", reason)
        }

        static func importSummary(added: Int, skipped: Int) -> String {
            L10n.format("search.import.summary", added, skipped)
        }
    }

    // MARK: - Player

    enum Player {
        static var loading: String { L10n.text("player.loading") }
        static var errorTitle: String { L10n.text("player.error.title") }
        static var favoriteAdd: String { L10n.text("player.favorite.add") }
        static var favoriteRemove: String { L10n.text("player.favorite.remove") }
        static var ratingInfo: String { L10n.text("player.ratingInfo") }

        static func accountID(_ id: String) -> String {
            L10n.format("player.accountId", id)
        }

        static func accountID(server: String, id: String) -> String {
            L10n.format("player.accountIdWithServer", server, id)
        }

        static var clan: String { L10n.text("player.clan") }
        static var registered: String { L10n.text("player.registered") }
        static var lastBattle: String { L10n.text("player.lastBattle") }

        static var battleType: String { L10n.text("player.battleType") }

        static var statsOverview: String { L10n.text("player.stats.overview") }
        static var statsBattles: String { L10n.text("player.stats.battles") }
        static var statsWinRate: String { L10n.text("player.stats.winRate") }
        static var statsAverageDamage: String { L10n.text("player.stats.avgDamage") }
        static var statsAverageFrags: String { L10n.text("player.stats.avgFrags") }
        static var statsAverageXP: String { L10n.text("player.stats.avgXP") }
        static var statsSurvivalRate: String { L10n.text("player.stats.survivalRate") }

        static var detailsTitle: String { L10n.text("player.details.title") }
        static var winDrawLoss: String { L10n.text("player.details.winDrawLoss") }
        static var totalDamage: String { L10n.text("player.details.totalDamage") }
        static var totalXP: String { L10n.text("player.details.totalXP") }
        static var totalFrags: String { L10n.text("player.details.totalFrags") }
        static var hitRate: String { L10n.text("player.details.hitRate") }
        static var killDeath: String { L10n.text("player.details.kd") }
        static var potentialDamage: String { L10n.text("player.details.potentialDamage") }
        static var spottingDamage: String { L10n.text("player.details.spottingDamage") }
        static var shipsSpotted: String { L10n.text("player.details.shipsSpotted") }
        static var planesDestroyed: String { L10n.text("player.details.planesDestroyed") }
        static var survivedBattles: String { L10n.text("player.details.survivedBattles") }
        static var survivedWinRate: String { L10n.text("player.details.survivedWinRate") }

        static var recordsTitle: String { L10n.text("player.records.title") }
        static var hiddenTitle: String { L10n.text("player.hidden.title") }
        static var hiddenMessage: String { L10n.text("player.hidden.message") }

        static func shipsTitle(_ count: String) -> String {
            L10n.format("player.ships.title", count)
        }
        static var shipsEmpty: String { L10n.text("player.ships.empty") }
        static var sort: String { L10n.text("player.ships.sort") }
        static func shipAverageDamage(_ value: String) -> String {
            L10n.format("player.ships.avgDamage", value)
        }
        static func shipSubtitle(type: String, battles: String, winRate: String) -> String {
            L10n.format("player.ships.subtitle", type, battles, winRate)
        }
    }

    // MARK: - Charts

    /// Titles and axis names of the charts on the player page. The plotted
    /// metrics reuse the labels of the statistics cards.
    enum Chart {
        static var trendTitle: String { L10n.text("player.charts.trend.title") }
        static var breakdownTitle: String { L10n.text("player.charts.breakdown.title") }
        static var shipType: String { L10n.text("player.charts.breakdown.shipType") }
        static var tier: String { L10n.text("player.charts.breakdown.tier") }
        /// Axis name; only read out by assistive technology.
        static var day: String { L10n.text("player.charts.axis.day") }
    }

    // MARK: - Battle types

    /// Names of the battle types the API reports in `battleTypeInfo`.
    enum BattleMode {
        static var pvp: String { L10n.text("battleMode.pvp") }
        static var pvpSolo: String { L10n.text("battleMode.pvp.solo") }
        static var pvpDiv2: String { L10n.text("battleMode.pvp.div2") }
        static var pvpDiv3: String { L10n.text("battleMode.pvp.div3") }

        static var ranked: String { L10n.text("battleMode.ranked") }
        static var rankedSolo: String { L10n.text("battleMode.ranked.solo") }
        static var rankedDiv2: String { L10n.text("battleMode.ranked.div2") }
        static var rankedDiv3: String { L10n.text("battleMode.ranked.div3") }

        static var rankedOld: String { L10n.text("battleMode.rankedOld") }
        static var rankedOldSolo: String { L10n.text("battleMode.rankedOld.solo") }
        static var rankedOldDiv2: String { L10n.text("battleMode.rankedOld.div2") }
        static var rankedOldDiv3: String { L10n.text("battleMode.rankedOld.div3") }

        static var clan: String { L10n.text("battleMode.clan") }
        static var brawl: String { L10n.text("battleMode.brawl") }
        static var operations: String { L10n.text("battleMode.operations") }

        static var coop: String { L10n.text("battleMode.coop") }
        static var coopSolo: String { L10n.text("battleMode.coop.solo") }
        static var coopDiv2: String { L10n.text("battleMode.coop.div2") }
        static var coopDiv3: String { L10n.text("battleMode.coop.div3") }

        static var rating: String { L10n.text("battleMode.rating") }
        static var ratingSolo: String { L10n.text("battleMode.rating.solo") }
        static var ratingDiv: String { L10n.text("battleMode.rating.div") }
    }

    // MARK: - Ship sorting

    enum Sort {
        static var battles: String { L10n.text("sort.battles") }
        static var winRate: String { L10n.text("sort.winRate") }
        static var averageDamage: String { L10n.text("sort.avgDamage") }
        static var rating: String { L10n.text("sort.rating") }
        static var lastBattle: String { L10n.text("sort.lastBattle") }
    }

    // MARK: - Ship metadata

    enum ShipType {
        static var battleship: String { L10n.text("ship.type.battleship") }
        static var cruiser: String { L10n.text("ship.type.cruiser") }
        static var destroyer: String { L10n.text("ship.type.destroyer") }
        static var airCarrier: String { L10n.text("ship.type.aircarrier") }
        static var submarine: String { L10n.text("ship.type.submarine") }
        static var auxiliary: String { L10n.text("ship.type.auxiliary") }
        static var unknown: String { L10n.text("ship.type.unknown") }
    }

    enum Nation {
        static func name(for nation: ShipNation) -> String {
            switch nation {
            case .usa: L10n.text("ship.nation.usa")
            case .japan: L10n.text("ship.nation.japan")
            case .germany: L10n.text("ship.nation.germany")
            case .ussr: L10n.text("ship.nation.ussr")
            case .uk: L10n.text("ship.nation.uk")
            case .france: L10n.text("ship.nation.france")
            case .italy: L10n.text("ship.nation.italy")
            case .panAsia: L10n.text("ship.nation.pan_asia")
            case .europe: L10n.text("ship.nation.europe")
            case .panAmerica: L10n.text("ship.nation.pan_america")
            case .netherlands: L10n.text("ship.nation.netherlands")
            case .spain: L10n.text("ship.nation.spain")
            case .commonwealth: L10n.text("ship.nation.commonwealth")
            case .latinAmerica: L10n.text("ship.nation.latin_america")
            case .events: L10n.text("ship.nation.events")
            case .unknown: L10n.text("ship.nation.unknown")
            }
        }
    }

    enum Ship {
        static func unknownShip(_ id: String) -> String {
            L10n.format("ship.unknown", id)
        }
        static func meta(tier: String, type: String, nation: String) -> String {
            L10n.format("ship.detail.meta", tier, type, nation)
        }
        static func lastBattle(_ date: String) -> String {
            L10n.format("ship.detail.lastBattle", date)
        }
    }

    // MARK: - Personal rating

    enum Rating {
        static func label(for tier: RatingTier) -> String {
            switch tier {
            case .unknown: L10n.text("rating.tier.unknown")
            case .bad: L10n.text("rating.tier.bad")
            case .belowAverage: L10n.text("rating.tier.belowAverage")
            case .average: L10n.text("rating.tier.average")
            case .good: L10n.text("rating.tier.good")
            case .veryGood: L10n.text("rating.tier.veryGood")
            case .great: L10n.text("rating.tier.great")
            case .unicum: L10n.text("rating.tier.unicum")
            case .superUnicum: L10n.text("rating.tier.superUnicum")
            }
        }

        enum Scale {
            static var title: String { L10n.text("ratingScale.title") }
            static var footer: String { L10n.text("ratingScale.footer") }
        }
    }

    // MARK: - Records

    enum Record {
        static var maxDamage: String { L10n.text("record.maxDamage") }
        static var maxFrags: String { L10n.text("record.maxFrags") }
        static var maxXP: String { L10n.text("record.maxXp") }
        static var maxPlanes: String { L10n.text("record.maxPlanes") }
        static var maxSpotted: String { L10n.text("record.maxSpotted") }
        static var maxAgro: String { L10n.text("record.maxAgro") }
        static var maxScouting: String { L10n.text("record.maxScouting") }
    }

    // MARK: - About

    /// Copy of the about page reachable from the last item of the favorites menu.
    enum About {
        static var title: String { L10n.text("about.title") }
        /// One-line description shown under the app name.
        static var tagline: String { L10n.text("about.tagline") }

        /// Version line; the first argument is the marketing version, the
        /// second the build number.
        static func version(_ version: String, build: String) -> String {
            L10n.format("about.version", version, build)
        }

        static var linksSection: String { L10n.text("about.links.section") }
        static var github: String { L10n.text("about.github") }
        static var githubSubtitle: String { L10n.text("about.github.subtitle") }
        static var yuyuko: String { L10n.text("about.yuyuko") }
        static var yuyukoSubtitle: String { L10n.text("about.yuyuko.subtitle") }
        static var disclaimer: String { L10n.text("about.disclaimer") }
        static var developer: String { L10n.text("about.developer") }
    }

    // MARK: - Arena

    /// The live battle page fed by the PC bridge. The protocol and the field
    /// assumptions of `tempArenaInfo.json` are described in
    /// `.agents/skills/wows-arena-bridge/SKILL.md`.
    enum Arena {
        /// Navigation title; the same word as the tab label.
        static var title: String { L10n.text("tab.arena") }
        /// Primary button of the unpaired state and title of the pairing sheet.
        static var connect: String { L10n.text("arena.connect") }

        enum Unpaired {
            static var title: String { L10n.text("arena.unpaired.title") }
            static var message: String { L10n.text("arena.unpaired.message") }
            static var download: String { L10n.text("arena.unpaired.download") }
        }

        enum State {
            static var connecting: String { L10n.text("arena.state.connecting") }
            static var connected: String { L10n.text("arena.state.connected") }
            static var waiting: String { L10n.text("arena.state.waiting") }
            static var waitingMessage: String { L10n.text("arena.state.waiting.message") }
            static var disconnected: String { L10n.text("arena.state.disconnected") }
            static var disconnectedMessage: String { L10n.text("arena.state.disconnected.message") }
        }

        enum Pair {
            static var discovered: String { L10n.text("arena.pair.discovered") }
            static var searching: String { L10n.text("arena.pair.searching") }
            static var none: String { L10n.text("arena.pair.none") }
            static var manual: String { L10n.text("arena.pair.manual") }
            static var host: String { L10n.text("arena.pair.host") }
            static var port: String { L10n.text("arena.pair.port") }
            static var token: String { L10n.text("arena.pair.token") }
            static var submit: String { L10n.text("arena.pair.submit") }
            static var errorHost: String { L10n.text("arena.pair.error.host") }
            static var errorPort: String { L10n.text("arena.pair.error.port") }
            static var errorToken: String { L10n.text("arena.pair.error.token") }
            static var errorUnauthorized: String { L10n.text("arena.pair.error.unauthorized") }
            static var errorUnreachable: String { L10n.text("arena.pair.error.unreachable") }
            static var errorProtocol: String { L10n.text("arena.pair.error.protocol") }
            static var errorRateLimited: String { L10n.text("arena.pair.error.rateLimited") }
        }

        enum Summary {
            static var map: String { L10n.text("arena.summary.map") }
            static var mode: String { L10n.text("arena.summary.mode") }
            static var started: String { L10n.text("arena.summary.started") }
            static var previous: String { L10n.text("arena.summary.previous") }
            static var previousMessage: String { L10n.text("arena.summary.previous.message") }
            static var statsNote: String { L10n.text("arena.summary.statsNote") }
        }

        enum Section {
            static var allies: String { L10n.text("arena.section.allies") }
            static var enemies: String { L10n.text("arena.section.enemies") }
        }

        enum Row {
            static var loading: String { L10n.text("arena.row.loading") }
            static var noStats: String { L10n.text("arena.row.noStats") }
            static var hidden: String { L10n.text("arena.row.hidden") }
            static var bot: String { L10n.text("arena.row.bot") }
            static var failed: String { L10n.text("arena.row.failed") }
            static var shipRating: String { L10n.text("arena.row.shipRating") }
            static var playerRating: String { L10n.text("arena.row.playerRating") }

            /// Assistive summary of a row: ship name, nickname, rating, win
            /// rate and battle count.
            static func accessibility(
                ship: String,
                nickname: String,
                rating: String,
                winRate: String,
                battles: String
            ) -> String {
                L10n.format("arena.row.a11y", ship, nickname, rating, winRate, battles)
            }
        }

        enum Menu {
            static var reconnect: String { L10n.text("arena.menu.reconnect") }
            static var forget: String { L10n.text("arena.menu.forget") }
            static var server: String { L10n.text("arena.menu.server") }
        }

        static var serverPrompt: String { L10n.text("arena.server.prompt") }
        static var disclaimer: String { L10n.text("arena.disclaimer") }
    }

    // MARK: - Errors

    enum Error {
        static var invalidURL: String { L10n.text("error.invalidURL") }
        static func httpStatus(_ code: String) -> String {
            L10n.format("error.httpStatus", code)
        }
        static func api(_ code: String) -> String {
            L10n.format("error.api", code)
        }
        static var notFound: String { L10n.text("error.notFound") }
        static var missingData: String { L10n.text("error.missingData") }
        static func decoding(_ message: String) -> String {
            L10n.format("error.decoding", message)
        }
        static var unknown: String { L10n.text("error.unknown") }
    }
}
