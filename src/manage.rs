use super::*;
use crate::media::Dialog;
use gpui_kit::{
    assets::IconName,
    component::menu::{PopupMenu, PopupMenuItem},
};

impl Desktop {
    pub(super) fn run_task<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        run: impl FnOnce(Client) -> jfc_core::api::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(client) = self.client.clone() else { return };
        let profile = self.cache_dir.clone();
        let task = cx.background_spawn(async move { run(client) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                match result {
                    Ok(value) => done(app, value, cx),
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn manage_actions(&self, items: &[Item], card: bool) -> Vec<(&'static str, IconName)> {
        let mut actions = Vec::new();
        if self.policy.is_administrator || self.policy.enable_collection_management {
            if items.iter().all(|item| {
                matches!(
                    item.kind.as_str(),
                    "Movie"
                        | "Series"
                        | "Season"
                        | "Episode"
                        | "Video"
                        | "MusicVideo"
                        | "MusicAlbum"
                        | "MusicArtist"
                        | "Book"
                        | "AudioBook"
                )
            }) {
                actions.push(("Add to collection", IconName::FolderPlus));
            }
            if card && self.content.item.as_ref().is_some_and(|i| i.kind == "BoxSet") {
                actions.push(("Remove from collection", IconName::FolderMinus));
            }
        }
        if items.iter().all(|item| item.can_delete) {
            actions.push(("Delete", IconName::Trash));
        }
        actions
    }

    pub(super) fn manage_menu(
        mut menu: PopupMenu,
        app: WeakEntity<Self>,
        at: Option<(usize, usize)>,
        actions: &[(&'static str, IconName)],
    ) -> PopupMenu {
        if !actions.is_empty() && !menu.is_empty() {
            menu = menu.separator();
        }
        for &(label, icon) in actions {
            let app = app.clone();
            menu = menu.item(PopupMenuItem::new(label).icon(icon).on_click(move |_, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    if let Some(item) = app.media_item(at).cloned() {
                        app.media_action(label, vec![item], at.is_none(), window, cx);
                    }
                });
            }));
        }
        menu
    }

    pub(super) fn manage_action(&mut self, label: &str, items: &[Item], cx: &mut Context<Self>) -> bool {
        match label {
            "Delete" => self.media_dialog = Some(Dialog::Delete(items.to_vec())),
            "Remove from collection" => {
                if let Page::Details(id) = &self.page {
                    let id = id.clone();
                    let ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
                    self.server_action(cx, move |client| client.change_collection(&id, &ids, false));
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}
