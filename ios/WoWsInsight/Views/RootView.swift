import SwiftUI

struct RootView: View {
    @State private var favorites = FavoritesStore()

    var body: some View {
        TabView {
            Tab(L10n.Tab.search, systemImage: "magnifyingglass") {
                SearchView()
            }

            Tab(L10n.Tab.arena, systemImage: "person.2") {
                ArenaView()
            }
        }
        .environment(favorites)
    }
}

extension View {
    /// Hides the root tab bar while a secondary page is on screen, so the
    /// pushed page gets the full height; popping back shows it again.
    ///
    /// The tab bar belongs to `RootView`'s `TabView`; every page pushed inside
    /// one of its `NavigationStack`s must opt out of it.
    func hidesRootTabBar() -> some View {
        toolbar(.hidden, for: .tabBar)
    }
}

/// A short explanation of the wows-numbers colour scale.
struct RatingScaleView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(RatingTier.allCases.filter { $0 != .unknown }) { tier in
                        HStack(spacing: 12) {
                            Circle()
                                .fill(tier.color)
                                .frame(width: 10, height: 10)
                            Text(tier.label)
                            Spacer()
                            Text(tier.rangeLabel)
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                        }
                    }
                } footer: {
                    Text(L10n.Rating.Scale.footer)
                }
            }
            .navigationTitle(L10n.Rating.Scale.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Common.done) { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
