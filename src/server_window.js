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
if (page !== "Admin Panel") return;

const names = new Map([
    ["#/dashboard", "Admin Panel"],
    ["#/dashboard/plugins", "Server Plugins"],
    ["#/dashboard/branding", "Server Themes & Branding"]
]);

function updateLabels() {
    const plugins = document.getElementById("plugins-subheader");
    if (plugins && plugins.textContent !== "Server extensions") plugins.textContent = "Server extensions";
    for (const [route, title] of names) {
        const links = document.querySelectorAll(`a[href="${route}"] .MuiListItemText-primary`);
        for (const link of links) {
            if (link.textContent !== title) link.textContent = title;
        }
    }
}

document.addEventListener("DOMContentLoaded", () => {
    updateLabels();
    new MutationObserver(updateLabels).observe(document.body, {childList: true, subtree: true});
});
