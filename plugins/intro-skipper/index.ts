jf.on("playback.start", async ({item}) => {
    if (item.Type !== "Episode") return
    const {Chapters = []} = await jf.api.get("Users/{userId}/Items/" + item.Id)
    if (jf.player.state.item?.Id !== item.Id) return
    const index = Chapters.findIndex(c => /^(intro|opening|op)(\b|$)/i.test(c.Name))
    if (index < 0 || !Chapters[index + 1]) return
    jf.player.setSkipSegments([{
        startMs: Math.floor(Chapters[index].StartPositionTicks / 10000),
        endMs: Math.floor(Chapters[index + 1].StartPositionTicks / 10000),
        type: "intro",
        auto: true
    }])
})
