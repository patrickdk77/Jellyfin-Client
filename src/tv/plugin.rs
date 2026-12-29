//! What a TV can change in the settings of a plugin besides single values.
use super::{entry::Entry, list::Line, *};
use jfc_plugins::Setting;
use serde_json::{Value, json};

impl Desktop {
    /// A setting of a plugin with its value.
    pub(crate) fn tv_setting_of(&self, id: &str, key: &str) -> Option<(&Setting, Value)> {
        let plugin = self
            .plugins
            .installed()
            .iter()
            .find(|plugin| plugin.manifest.id == id)?;
        let setting = plugin.manifest.settings.iter().find(|setting| setting.key == key)?;
        let values = self.plugins.engine.settings(id).unwrap_or_default();
        let value = values.get(key).unwrap_or(&setting.default).clone();
        Some((setting, value))
    }

    pub(crate) fn tv_set_plugin(&mut self, id: &str, key: &str, value: Value) {
        if let Err(e) = self.plugins.engine.set_setting(id, key, value) {
            self.notice = e.to_string();
        }
    }

    /// The lines of a setting that is a list: a field for a new entry and the ones that are in it.
    pub(super) fn tv_entries_of(&self, id: &str, key: &str, cx: &App) -> Vec<Entry> {
        let Some((setting, value)) = self.tv_setting_of(id, key) else {
            return Vec::new();
        };
        let items: Vec<Value> = value.as_array().cloned().unwrap_or_default();
        let place = (id.to_owned(), key.to_owned());
        let mut lines = Vec::new();
        if let Some(field) = self.tv.fields.get("entry") {
            let (known, place) = (items.clone(), place.clone());
            let add = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let Some(field) = app.tv.fields.get("entry").cloned() else {
                    return;
                };
                let text = field.read(cx).value().trim().to_owned();
                if !text.is_empty() {
                    let all = known.iter().cloned().chain([json!(text)]).collect();
                    app.tv_set_plugin(&place.0, &place.1, Value::Array(all));
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                }
            };
            let new = Entry::field(t!("New entry"), field, add.clone());
            lines.push(new.about(t!("Type it and go on to add it to the list.")));
            if !field.read(cx).value().trim().is_empty() {
                lines.push(Entry::press(t!("Add to the list"), add));
            }
        }
        if !items.is_empty() {
            lines.push(Entry::title(t!("In the list")));
        }
        let entry = |(n, item): (usize, &Value)| {
            let text = item.as_str().map_or_else(|| item.to_string(), str::to_owned);
            let rest: Vec<_> = items.iter().enumerate().filter(|(other, _)| *other != n).collect();
            let rest = Value::Array(rest.into_iter().map(|(_, item)| item.clone()).collect());
            let place = place.clone();
            let list = Entry::list(&text, move |_| {
                let (rest, place) = (rest.clone(), place.clone());
                let remove = Line::new(t!("Remove"), move |app, _, _| {
                    app.tv.list = None;
                    app.tv_set_plugin(&place.0, &place.1, rest.clone());
                });
                vec![Line::new(t!("Keep"), |app, _, _| app.tv.list = None), remove]
            });
            Entry {
                // Two entries can have the same text.
                id: format!("entry {n}"),
                ..list
            }
        };
        lines.extend(items.iter().enumerate().map(entry));
        if value != setting.default {
            let default = setting.default.clone();
            let list = Entry::list(t!("Reset the list"), move |_| {
                let (default, place) = (default.clone(), place.clone());
                let reset = Line::new(t!("Reset the list"), move |app, _, _| {
                    app.tv.list = None;
                    app.tv_set_plugin(&place.0, &place.1, default.clone());
                });
                vec![Line::new(t!("Keep my list"), |app, _, _| app.tv.list = None), reset]
            });
            lines.push(list.about(t!("The list is as it was at first.")));
        }
        lines
    }

    /// Sets everything back that the open plugin can be set to.
    pub(super) fn tv_reset_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = match self.tv.place.opened.clone() {
            settings::Opened::Plugin(id) => Some(id),
            _ => self.phone_open_plugin(),
        };
        let Some(id) = id else { return };
        let plugin = self.plugins.installed().iter().find(|plugin| plugin.manifest.id == id);
        let all = plugin
            .map(|plugin| plugin.manifest.settings.clone())
            .unwrap_or_default();
        for setting in all {
            if let Some(field) = self.plugins.input(&id, &setting.key).cloned() {
                let text = setting.default.as_str().unwrap_or_default().to_owned();
                field.update(cx, |field, cx| field.set_value(text, window, cx));
            }
            self.tv_set_plugin(&id, &setting.key, setting.default);
        }
        self.plugins.forget_sliders(&id);
    }
}
