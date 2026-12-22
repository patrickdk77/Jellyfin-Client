let listened = 0
let submitted = false
let last = 0

jf.on("playback.start", () => {
    last = 0
    submitted = false
    listened = 0
})

jf.on("playback.progress", async ({positionMs, durationMs, paused}) => {
    const item = jf.player.state.item
    if (submitted || item?.Type !== "Audio" || !item.Artists?.length || durationMs < 30000) return
    const delta = positionMs - last
    last = positionMs
    if (!paused && delta > 0 && delta < 3000) listened += delta
    if (listened < Math.min(durationMs / 2, 240000)) return
    const token = jf.settings.get("token")
    if (!token) return
    submitted = true
    const response = await jf.http.fetch("https://api.listenbrainz.org/1/submit-listens", {
        method: "POST",
        headers: { Authorization: "Token " + token },
        body: { listen_type: "single", payload: [{
            listened_at: Math.floor((Date.now() - listened) / 1000),
            track_metadata: { artist_name: item.Artists.join(", "), track_name: item.Name, release_name: item.Album }
        }] }
    })
    if (!response.ok) throw new Error("ListenBrainz returned " + response.status)
})
