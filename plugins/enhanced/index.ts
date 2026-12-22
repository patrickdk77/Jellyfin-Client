function apply() {
    jf.player.setProperty("sub-scale", jf.settings.get("scale"))
    jf.player.setRate(jf.settings.get("rate"))
}

jf.on("playback.start", apply)
jf.settings.onChange(apply)
