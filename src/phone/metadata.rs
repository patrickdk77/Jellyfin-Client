//! The form for the metadata of a title, and the sheet that lets the server read them again. The fields, their values
//! and what is sent are the ones of `src/metadata.rs` and `src/manage.rs`.

use super::{
    PhonePage, Screen,
    dialog::Parts,
    form::{Act, FormLine, Listed, Part, Row, Save, Start, Typed, act},
    frame::Line,
    names::EACH,
    parts::{Entry, Kind, Look, sheet_ink},
    sheet::{End, phone_head},
};
use crate::{
    Desktop, manage,
    media::Dialog,
    metadata::{self, AIR_DAYS, FIELDS, Field, LOCKABLE, field_choices, field_text, has_field, person_kinds},
};
use gpui_kit::{assets::IconName, prelude::*, *};
use jfc_text::{t, texts};
use serde_json::{Value, json};

/// The groups of the form and their fields. The first one has no heading.
const GROUPS: [(&str, &[&str]); 6] = [
    (
        "",
        &[
            "Name",
            "OriginalTitle",
            "ForcedSortName",
            "Album",
            "AlbumArtists",
            "ArtistItems",
            "ParentIndexNumber",
            "IndexNumber",
            "Taglines",
            "Overview",
        ],
    ),
    (
        texts!("Dates"),
        &[
            "PremiereDate",
            "EndDate",
            "ProductionYear",
            "DateCreated",
            "Status",
            "AirDays",
            "AirTime",
        ],
    ),
    (
        texts!("Ratings"),
        &["OfficialRating", "CustomRating", "CommunityRating", "CriticRating"],
    ),
    (
        texts!("Genres, studios and tags"),
        &["Genres", "Studios", "Tags", "ProductionLocations"],
    ),
    (
        texts!("Order and format"),
        &[
            "DisplayOrder",
            "AirsBeforeSeasonNumber",
            "AirsAfterSeasonNumber",
            "AirsBeforeEpisodeNumber",
            "Video3DFormat",
        ],
    ),
    (
        texts!("Language of the metadata"),
        &["PreferredMetadataLanguage", "PreferredMetadataCountryCode"],
    ),
];

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

impl Desktop {
    pub(super) fn phone_metadata(
        &mut self,
        id: String,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let look = &self.phone_look();
        let item = self.content.server_data["Item"].clone();
        let line = Line {
            second: text(&item, "Name").to_owned().into(),
            ..Line::new(t!("Metadata"))
        };
        if item.is_null() {
            let parts = self.phone_not_here(look, screen, cx);
            return self.phone_lines_page(line, parts, look, screen);
        }
        self.phone_start_form(true);
        let kind = text(&item, "Type").to_owned();
        let mut parts = Vec::new();
        for (title, keys) in GROUPS {
            let mut own = Vec::new();
            for key in keys {
                if *key == "AirDays" && kind == "Series" {
                    own.push(self.phone_marks_line(t!("Air days"), "AirDays", &AIR_DAYS, look, screen, cx));
                }
                let field = FIELDS
                    .iter()
                    .find(|(_, own, _, kinds)| own == key && has_field(kinds, &kind));
                if let Some(&(name, key, field, _)) = field {
                    own.push(self.phone_metadata_field((t(name), key, field), &item, look, screen, window, cx));
                }
            }
            if !own.is_empty() && !title.is_empty() {
                parts.push(self.phone_form_title(t(title), None, look, screen));
            }
            parts.extend(own);
        }
        if kind != "Person" {
            parts.extend(self.phone_people_of(look, screen, cx));
        }
        let ids = self.phone_provider_ids();
        if !ids.is_empty() {
            parts.push(self.phone_form_title(t!("IDs of the providers"), None, look, screen));
        }
        for (key, name) in ids {
            let start = || Start {
                text: text(&item["ProviderIds"], &key).to_owned(),
                ..Default::default()
            };
            let field = self.phone_field_of(&format!("id-{key}"), start, window, cx);
            let names = [name.into(), SharedString::default()];
            parts.push(self.phone_form_field(names, &field, look, screen, window, cx));
        }
        parts.push(self.phone_form_title(t!("Protection"), None, look, screen));
        let is_locked = *self.phone_value_of("LockData") == true;
        let lock = act(move |app, _, _| app.phone_set_value("LockData", (!is_locked).into()));
        let lock = FormLine::switch(t!("Lock all metadata"), is_locked, lock);
        let lock = lock.about(t!("A refresh leaves them as they are."));
        parts.push(self.phone_form_line("LockData", lock, look, screen, cx));
        if !is_locked {
            let fields = self.phone_marks_line(t!("Locked fields"), "LockedFields", &LOCKABLE, look, screen, cx);
            parts.push(fields);
        }
        let save = Save {
            name: t!("Save to server").into(),
            kind: Kind::Main,
            run: act(move |app, _, cx| {
                if !app.phone_has_changes(cx) {
                    return;
                }
                let typed = app.phone_metadata_typed(&kind, cx);
                app.phone_order(t!("Saved"), cx, |app, cx| app.save_metadata(&id, typed, cx));
            }),
        };
        self.phone_form_page(line, parts, Some(save), look, screen, cx)
    }

    /// A line for several days or fields that are on or off.
    fn phone_marks_line(
        &self,
        name: &'static str,
        key: &'static str,
        all: &'static [(&'static str, &'static str)],
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = self.phone_value_of(key).as_array().cloned().unwrap_or_default();
        let names = all.iter().filter(|(own, _)| chosen.iter().any(|value| value == own));
        let names: Vec<_> = names.map(|(_, name)| t(name)).collect();
        let now = match names.as_slice() {
            [] => t!("None").to_owned(),
            [one] => (*one).to_owned(),
            names => t!("%{count} selected", count = names.len()),
        };
        let open = act(move |app, _, cx| {
            let make = move |app: &Self| {
                let chosen = app.phone_value_of(key).as_array().cloned().unwrap_or_default();
                let parts = all.iter().map(|&(own, name)| {
                    let is_on = chosen.iter().any(|value| value == own);
                    let turn = act(move |app, _, _| app.phone_turn_entry(key, own, !is_on));
                    Part::Switch(t(name).into(), is_on, turn)
                });
                Some(Listed {
                    name: name.into(),
                    parts: parts.collect(),
                })
            };
            app.phone_open_lines(make, cx);
        });
        self.phone_form_line(key, FormLine::value(name, now, open), look, screen, cx)
    }

    fn phone_metadata_field(
        &mut self,
        (name, key, field): (&'static str, &'static str, Field),
        item: &Value,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if field == Field::Choice {
            let choices = move |app: &Self| {
                let current = app.phone_value_of(key).as_str().unwrap_or_default().to_owned();
                let data = &app.content.server_data;
                let choices = field_choices(key, text(&data["Item"], "Type"), &data["Editor"], &current);
                (choices, current)
            };
            let (all, current) = choices(self);
            let now = all
                .iter()
                .find(|(own, _)| *own == current)
                .map(|(_, name)| name.clone());
            let open = act(move |app, _, cx| {
                let make = move |app: &Self| {
                    let (all, current) = choices(app);
                    let picks = all.into_iter().map(|(value, name)| {
                        let is_on = value == current;
                        let choose = act(move |app, _, _| {
                            let value = if value.is_empty() {
                                Value::Null
                            } else {
                                value.as_str().into()
                            };
                            app.phone_set_value(key, value);
                        });
                        Part::Pick(name.into(), is_on, choose)
                    });
                    Some(Listed {
                        name: name.into(),
                        parts: picks.collect(),
                    })
                };
                app.phone_open_lines(make, cx);
            });
            let line = FormLine::value(name, now.unwrap_or_default(), open);
            return self.phone_form_line(key, line, look, screen, cx);
        }
        let own = field_text(&item[key], field);
        let start = || Start {
            is_long: matches!(field, Field::Area | Field::Lines | Field::Names) || own.contains('\n'),
            text: own,
            hint: match key {
                "ForcedSortName" => text(item, "SortName").to_owned().into(),
                _ if field == Field::Date => t!("YYYY-MM-DD").into(),
                _ => SharedString::default(),
            },
            ..Default::default()
        };
        let about = if matches!(field, Field::Lines | Field::Names) {
            t(EACH)
        } else {
            ""
        };
        let own = self.phone_field_of(key, start, window, cx);
        self.phone_form_field([name.into(), about.into()], &own, look, screen, window, cx)
    }

    /// The providers that have a number for the title, with the names of these numbers.
    fn phone_provider_ids(&self) -> Vec<(String, String)> {
        let infos = self.content.server_data["Editor"]["ExternalIdInfos"]
            .as_array()
            .into_iter()
            .flatten();
        let ids = infos.filter_map(|info| {
            let key = info["Key"].as_str()?.to_owned();
            let name = [text(info, "Name"), text(info, "Type")].join(" ");
            Some((key, t!("%{provider} ID", provider = name.trim())))
        });
        ids.collect()
    }

    /// Everything that stands in the fields.
    fn phone_metadata_typed(&self, kind: &str, cx: &App) -> metadata::Typed {
        let fields = FIELDS.iter().filter(|(.., kinds)| has_field(kinds, kind));
        let texts = fields.filter_map(|(_, key, field, _)| {
            let (initial, text) = self.phone_text_of(key, cx)?;
            Some((*key, *field, initial, text))
        });
        let ids = self.phone_provider_ids().into_iter().filter_map(|(key, _)| {
            let (_, text) = self.phone_text_of(&format!("id-{key}"), cx)?;
            Some((key, text.trim().to_owned()))
        });
        let people = self.content.admin_edits["People"].as_array().into_iter().flatten();
        let people = people.map(|person| ["Name", "Role"].map(|key| text(person, key).to_owned()));
        metadata::Typed {
            texts: texts.collect(),
            ids: ids.collect(),
            people: people.collect(),
        }
    }

    /// The people of the title. The plus adds one.
    fn phone_people_of(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let add = act(|app, window, cx| {
            if !app.phone_is_free() {
                return;
            }
            app.add_person();
            let people = app.content.admin_edits["People"].as_array();
            if let Some(row) = people.and_then(|people| people.last()?["Row"].as_u64()) {
                app.phone_open_person(row, window, cx);
            }
        });
        let add = self.phone_row_button("add", IconName::Plus, t!("Add person"), add, screen, cx);
        let mut parts = vec![self.phone_form_title(t!("People"), Some(add), look, screen)];
        let kinds = person_kinds();
        let people = self.content.admin_edits["People"].as_array().into_iter().flatten();
        parts.extend(people.map(|person| {
            let row = person["Row"].as_u64().unwrap_or_default();
            let kind = text(person, "Type");
            let kind = kinds.iter().find(|(own, _)| own == kind).map_or("", |(_, name)| name);
            let about = [kind, text(person, "Role")].into_iter().filter(|text| !text.is_empty());
            let about = about.collect::<Vec<_>>().join(", ");
            let line = Row {
                name: text(person, "Name").to_owned().into(),
                second: about.into(),
                open: Some(act(move |app, window, cx| {
                    // The answer of the server can bring other people.
                    if app.phone_is_free() {
                        app.phone_open_person(row, window, cx);
                    }
                })),
                ..Default::default()
            };
            self.phone_row(("person", row), line, look, screen, cx)
        }));
        parts
    }

    /// Changes one of the people.
    fn phone_set_person(&mut self, row: u64, change: impl FnOnce(&mut Value)) {
        let people = self.content.admin_edits.get_mut("People").and_then(Value::as_array_mut);
        if let Some(person) = people.into_iter().flatten().find(|person| person["Row"] == row) {
            change(person);
        }
    }

    fn phone_open_person(&mut self, row: u64, window: &mut Window, cx: &mut Context<Self>) {
        let person = move |app: &Self| {
            let mut people = app.content.admin_edits["People"].as_array()?.iter();
            people.find(|person| person["Row"] == row).cloned()
        };
        let Some(known) = person(self) else { return };
        let fields = [(t!("Name"), "Name"), (t!("Role"), "Role")].map(|(name, key)| {
            let text = text(&known, key).to_owned();
            let field = Self::phone_line_field(text, SharedString::default(), false, window, cx);
            (name.into(), field)
        });
        let is_new = text(&known, "Name").is_empty();
        let make = move |app: &Self| {
            let person = person(app)?;
            let kind = text(&person, "Type").to_owned();
            let now = person_kinds().into_iter().find(|(own, _)| *own == kind);
            let now = now.map(|(_, name)| name).unwrap_or_else(|| t!("Unknown").into());
            let open = act(move |app, _, cx| {
                let picks = person_kinds().into_iter().map(|(own, name)| {
                    let is_on = own == kind;
                    let choose: Act = act(move |app, _, _| {
                        app.phone_set_person(row, |person| person["Type"] = own.as_str().into());
                    });
                    (name, is_on, choose)
                });
                app.phone_open_picks(t!("Type"), picks.collect(), cx);
            });
            let remove = Entry::new(IconName::Trash, t!("Remove"), move |app: &mut Self, window, cx| {
                app.phone_set_person(row, |person| person["Name"] = json!(""));
                app.phone_drop_people();
                app.focus.focus(window, cx);
            });
            let mut parts = vec![Part::Open(t!("Type").into(), now.into(), open)];
            parts.extend((!is_new).then_some(Part::Do(remove)));
            Some(Listed {
                name: SharedString::default(),
                parts,
            })
        };
        let typed = Typed {
            name: if is_new { t!("Add person") } else { t!("Person") }.into(),
            fields: fields.into(),
            make: Some(Box::new(make)),
            button: t!("Done").into(),
            take: Box::new(move |app, texts, window, cx| {
                let texts: Vec<_> = texts.iter().map(|text| text.trim()).collect();
                if texts[0].is_empty() {
                    app.notice = t!("Enter a name").into();
                    return;
                }
                app.phone_set_person(row, |person| {
                    person["Name"] = texts[0].into();
                    person["Role"] = texts[1].into();
                });
                app.phone_close_typed(window, cx);
            }),
        };
        self.phone_open_typed(typed, window, cx);
    }

    /// Forgets the people without a name, like a new one whose sheet was closed.
    pub(super) fn phone_drop_people(&mut self) {
        let people = self.content.admin_edits.get_mut("People").and_then(Value::as_array_mut);
        if let Some(people) = people {
            people.retain(|person| !text(person, "Name").is_empty());
        }
    }

    /// What the server reads again, for one title or for several.
    pub(super) fn phone_refresh_sheet(
        &self,
        refresh: &manage::Refresh,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Parts {
        let head = phone_head(screen, t!("Refresh metadata").into(), None, Vec::new());
        let modes = [
            ("scan", t!("Scan for new and updated files")),
            ("missing", t!("Search for missing metadata")),
            ("all", t!("Replace all metadata")),
        ];
        type Change = fn(&mut manage::Refresh, &'static str);
        let line = |id: &'static str, name: &'static str, end: End, change: Change, cx: &mut Context<Self>| {
            let words = [name.into(), SharedString::default()];
            let line = self.phone_line(screen, id, None, words, end).aria_label(name);
            line.on_click(cx.listener(move |app, _, _, cx| {
                if let Some(Dialog::Refresh(refresh)) = &mut app.media_dialog {
                    change(refresh, id);
                }
                cx.notify();
            }))
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        for (mode, name) in modes {
            let is_on = refresh.mode == mode;
            let end = if is_on { End::Check } else { End::Nothing };
            let line = line(mode, name, end, |refresh, mode| refresh.mode = mode, cx);
            lines.push(line.role(Role::RadioButton).aria_selected(is_on).into_any_element());
        }
        if refresh.mode != "scan" {
            lines.push(self.phone_rule(screen, sheet_ink().opacity(0.1)).into_any_element());
            let turn: Change = |refresh, _| refresh.images = !refresh.images;
            let images = line(
                "images",
                t!("Replace existing images"),
                End::Switch(refresh.images),
                turn,
                cx,
            );
            let images = images.role(Role::Switch).aria_toggled(refresh.images.into());
            lines.push(images.into_any_element());
            if refresh.has_trickplay() {
                let turn: Change = |refresh, _| refresh.trickplay = !refresh.trickplay;
                let name = t!("Replace existing trickplay images");
                let trickplay = line("trickplay", name, End::Switch(refresh.trickplay), turn, cx);
                let trickplay = trickplay.role(Role::Switch).aria_toggled(refresh.trickplay.into());
                lines.push(trickplay.into_any_element());
            }
        }
        (head, lines)
    }

    pub(super) fn phone_refresh_foot(&self, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let button = self.phone_wide_button(screen, "refresh-items", t!("Refresh"), None, Kind::Main);
        let button = button.on_click(cx.listener(|app, _, _, cx| {
            if let Some(Dialog::Refresh(refresh)) = app.media_dialog.take() {
                app.refresh_items(refresh, cx);
            }
            cx.notify();
        }));
        div().flex_none().px(side(16.)).pt(side(10.)).pb(side(4.)).child(button)
    }
}

#[cfg(test)]
mod tests {
    use super::{FIELDS, GROUPS};

    #[test]
    fn every_field_of_the_desktop_has_a_place() {
        let places: Vec<_> = GROUPS.iter().flat_map(|(_, keys)| keys.iter().copied()).collect();
        for (name, key, ..) in FIELDS {
            assert_eq!(places.iter().filter(|own| *own == key).count(), 1, "{name}");
        }
        for key in places {
            assert!(
                key == "AirDays" || FIELDS.iter().any(|(_, own, ..)| *own == key),
                "{key}"
            );
        }
    }
}
