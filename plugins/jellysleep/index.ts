let timer: number | undefined
const button = jf.ui.insert(".videoOsdBottom", "append", render())

function render() {
    return h("button", { onClick() {
        if (timer) {
            clearTimeout(timer)
            timer = undefined
        } else {
            timer = setTimeout(() => {
                timer = undefined
                jf.player.pause()
                button.update(render())
            }, jf.settings.get("minutes") * 60000)
        }
        button.update(render())
    } }, timer ? "Cancel sleep" : "Sleep " + jf.settings.get("minutes") + " min")
}

jf.settings.onChange(() => button.update(render()))
