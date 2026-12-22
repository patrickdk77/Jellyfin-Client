function update() {
    const client = jf.settings.get("client")
    const {item, paused} = jf.player.state
    if (!client || !item) return
    jf.discord.setActivity({
        type: item.Type === "Audio" ? "listening" : "watching",
        details: item.Name,
        state: paused ? "Paused" : item.SeriesName || item.Album || item.Type
    }, client)
}

jf.on("playback.start", update)
jf.on("playback.pause", update)
jf.on("playback.resume", update)
jf.on("playback.stop", () => {
    const client = jf.settings.get("client")
    if (client) jf.discord.setActivity(null, client)
})
