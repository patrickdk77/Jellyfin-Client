for (const [id, title, query] of [
    ["favorites", "Favorites", { Filters: "IsFavorite" }],
    ["collections", "Collections", { IncludeItemTypes: "BoxSet,Playlist" }]
] as const) {
    const row = jf.ui.homeSection({ id, title, async render() {
        if (!jf.user) return []
        const page = await jf.api.get("Items", {
            query: { ...query, UserId: jf.user.id, Recursive: true, Limit: 8 }
        })
        return page.Items
    } })
    jf.on("ready", () => row.refresh())
    jf.on("library.changed", () => row.refresh())
}
