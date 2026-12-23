if (!sessionStorage.getItem("adminStarted")) {
    server.DateLastAccessed = Date.now();
    localStorage.setItem("jellyfin_credentials", JSON.stringify({Servers: [server]}));
    sessionStorage.setItem("adminStarted", "1");
}

const names = new Map([
    ["#/dashboard", "Admin Panel"],
    ["#/dashboard/plugins", "Server Plugins"],
    ["#/dashboard/branding", "Server Themes & Branding"]
]);

function updateLabels() {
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
