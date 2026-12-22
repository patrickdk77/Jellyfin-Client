const bar = jf.ui.insert("#homeTab", "prepend", [])
let items = []
let index = 0

function rotate() {
    if (!items.length) return
    const item = items[index++ % items.length]
    bar.update(h("button", {itemId: item.Id}, "Featured   " + item.Name + (item.ProductionYear ? "   " + item.ProductionYear : "")))
}

jf.on("ready", async ({user}) => {
    items = []
    bar.update([])
    if (!user) return
    const page = await jf.api.get("Items", {query: {
        UserId: user.id, IncludeItemTypes: "Movie,Series", Recursive: true, SortBy: "Random", Limit: 12
    }})
    if (jf.user?.id !== user.id) return
    items = page.Items
    rotate()
})
setInterval(rotate, 12000)
