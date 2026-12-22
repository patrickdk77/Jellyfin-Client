import { settings, ui } from "jellyfin";

ui.menuItem({
    where: "item",
    title: "Say hello",
    onClick: item => ui.toast(`${settings.get("greeting")}, ${item.Name}`),
});
