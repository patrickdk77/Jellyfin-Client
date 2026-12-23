if (!sessionStorage.getItem("jfcStarted")) {
    server.DateLastAccessed = Date.now();
    localStorage.setItem("jellyfin_credentials", JSON.stringify({Servers: [server]}));
    sessionStorage.setItem("jfcStarted", "1");
}

if (page === "SyncPlay") {
    const pending = new MutationObserver(() => {
        const button = document.querySelector(".headerSyncButton:not(.hide)");
        if (button) {
            pending.disconnect();
            button.click();
        }
    });
    pending.observe(document, {childList: true, subtree: true, attributes: true, attributeFilter: ["class"]});
    setTimeout(() => pending.disconnect(), 30000);
}
