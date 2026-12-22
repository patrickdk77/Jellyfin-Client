const button = jf.ui.insert(".videoOsdBottom", "append", [])
jf.on("playback.start", ({item}) => {
    button.update(item.SeriesId ? h("button", { async onClick() {
        const page = await jf.api.get("Shows/" + item.SeriesId + "/Episodes", {
            query: { UserId: jf.user.id, SeasonId: item.SeasonId }
        })
        const body = page.Items.map(ep => h("button", {onClick() {
            jf.player.play(ep.Id)
        }}, ep.IndexNumber + ". " + ep.Name))
        await jf.ui.dialog({ title: item.SeriesName || "Episodes", body })
    } }, "Episodes") : [])
})
