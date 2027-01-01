use super::*;
use crate::ui::{button, check_box};
use gpui_kit::component::{
    checkbox::Checkbox,
    input::{Input, Textarea, TextareaState},
};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Field {
    Text,
    Tagline,
    Area,
    Number,
    Integer,
    Date,
    Lines,
    Names,
    Choice,
}

pub(super) const FIELDS: &[(&str, &str, Field, &str)] = &[
    (texts!("Title"), "Name", Field::Text, ""),
    (
        texts!("Original title"),
        "OriginalTitle",
        Field::Text,
        "Movie Series Season Episode Trailer Video MusicVideo BoxSet Book",
    ),
    (texts!("Sort title"), "ForcedSortName", Field::Text, ""),
    (texts!("Album"), "Album", Field::Text, "Audio MusicVideo"),
    (
        texts!("Album artists"),
        "AlbumArtists",
        Field::Names,
        "Audio MusicAlbum",
    ),
    (texts!("Artists"), "ArtistItems", Field::Names, "Audio MusicVideo"),
    (texts!("Season number"), "ParentIndexNumber", Field::Integer, "Episode"),
    (texts!("Episode number"), "IndexNumber", Field::Integer, "Episode"),
    (texts!("Season number"), "IndexNumber", Field::Integer, "Season"),
    (texts!("Disc number"), "ParentIndexNumber", Field::Integer, "Audio"),
    (texts!("Track number"), "IndexNumber", Field::Integer, "Audio"),
    (
        texts!("Airs before season"),
        "AirsBeforeSeasonNumber",
        Field::Integer,
        "Episode",
    ),
    (
        texts!("Airs after season"),
        "AirsAfterSeasonNumber",
        Field::Integer,
        "Episode",
    ),
    (
        texts!("Airs before episode"),
        "AirsBeforeEpisodeNumber",
        Field::Integer,
        "Episode",
    ),
    (texts!("Tagline"), "Taglines", Field::Tagline, "Movie Series Trailer"),
    (texts!("Overview"), "Overview", Field::Area, ""),
    (texts!("Status"), "Status", Field::Choice, "Series"),
    (texts!("Air time"), "AirTime", Field::Text, "Series"),
    (texts!("Release date"), "PremiereDate", Field::Date, "!Person"),
    (texts!("Born"), "PremiereDate", Field::Date, "Person"),
    (texts!("End date"), "EndDate", Field::Date, "Series"),
    (texts!("Died"), "EndDate", Field::Date, "Person"),
    (texts!("Birthplace"), "ProductionLocations", Field::Lines, "Person"),
    (texts!("Year"), "ProductionYear", Field::Integer, "!Person"),
    (texts!("Date added"), "DateCreated", Field::Date, ""),
    (texts!("Community rating"), "CommunityRating", Field::Number, "!Person"),
    (
        texts!("Critic rating"),
        "CriticRating",
        Field::Number,
        "Movie Series Trailer",
    ),
    (texts!("Parental rating"), "OfficialRating", Field::Choice, "!Person"),
    (texts!("Custom rating"), "CustomRating", Field::Choice, "!Person"),
    (texts!("Display order"), "DisplayOrder", Field::Choice, "Series BoxSet"),
    (
        texts!("3D format"),
        "Video3DFormat",
        Field::Choice,
        "Movie Episode Video MusicVideo Trailer",
    ),
    (texts!("Genres"), "Genres", Field::Lines, "!Person"),
    (texts!("Studios"), "Studios", Field::Names, "!Person"),
    (texts!("Tags"), "Tags", Field::Lines, ""),
    (
        texts!("Countries"),
        "ProductionLocations",
        Field::Lines,
        "Movie Series Trailer",
    ),
    (
        texts!("Metadata language"),
        "PreferredMetadataLanguage",
        Field::Choice,
        "",
    ),
    (
        texts!("Metadata country"),
        "PreferredMetadataCountryCode",
        Field::Choice,
        "",
    ),
];

pub(super) fn field_text(value: &Value, field: Field) -> String {
    let lines = |key: Option<&str>| {
        let entries = value.as_array().into_iter().flatten();
        entries
            .filter_map(|v| key.map_or(v, |key| &v[key]).as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    match field {
        Field::Names => lines(Some("Name")),
        Field::Lines => lines(None),
        Field::Tagline => value[0].as_str().unwrap_or_default().to_owned(),
        Field::Date => value.as_str().unwrap_or_default().chars().take(10).collect(),
        _ => match value {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        },
    }
}

fn field_value(text: &str, field: Field) -> Option<Value> {
    let text = text.trim();
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    Some(match field {
        Field::Names => lines.map(|name| json!({"Name": name})).collect(),
        Field::Lines => lines.collect(),
        Field::Tagline => lines.take(1).collect(),
        _ if text.is_empty() => Value::Null,
        Field::Number => json!(text.parse::<f64>().ok().filter(|n| n.is_finite())?),
        Field::Integer => json!(text.parse::<i32>().ok()?),
        Field::Date => json!(format!("{}T00:00:00Z", text.parse::<jiff::civil::Date>().ok()?)),
        _ => json!(text),
    })
}

/// Whether a field belongs to a title of this kind.
pub(super) fn has_field(kinds: &str, kind: &str) -> bool {
    match kinds.strip_prefix('!') {
        Some(hidden) => hidden != kind,
        None => kinds.is_empty() || kinds.split(' ').any(|k| k == kind),
    }
}

/// The values of a field with a list, first the one for nothing.
pub(super) fn field_choices(key: &str, kind: &str, editor: &Value, current: &str) -> Vec<(String, String)> {
    let listed = |list: &str, value: &str, name: &str| {
        editor[list]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| Some((v[value].as_str()?.to_owned(), v[name].as_str()?.to_owned())))
            .filter(|(value, _)| !value.is_empty())
            .collect::<Vec<_>>()
    };
    let mut choices = match key {
        "OfficialRating" | "CustomRating" => listed("ParentalRatingOptions", "Name", "Name"),
        "PreferredMetadataLanguage" => listed("Cultures", "TwoLetterISOLanguageName", "DisplayName"),
        "PreferredMetadataCountryCode" => listed("Countries", "TwoLetterISORegionName", "DisplayName"),
        "Status" => ["Continuing", "Ended", "Unreleased"]
            .map(|v| (v.to_owned(), language::server_word(v)))
            .to_vec(),
        "Video3DFormat" => [
            ("HalfSideBySide", t!("Half side by side")),
            ("FullSideBySide", t!("Full side by side")),
            ("HalfTopAndBottom", t!("Half top and bottom")),
            ("FullTopAndBottom", t!("Full top and bottom")),
            ("MVC", "MVC"),
        ]
        .map(|(v, name)| (v.to_owned(), name.to_owned()))
        .to_vec(),
        _ if kind == "BoxSet" => [("SortName", t!("Title")), ("PremiereDate", t!("Release date"))]
            .map(|(v, name)| (v.to_owned(), name.to_owned()))
            .to_vec(),
        _ => [
            ("originalAirDate", t!("Original air date")),
            ("absolute", t!("Absolute")),
            ("dvd", t!("DVD")),
            ("digital", t!("Digital")),
            ("storyArc", t!("Story arc")),
            ("production", t!("Production")),
            ("tv", t!("TV")),
        ]
        .map(|(v, name)| (v.to_owned(), name.to_owned()))
        .to_vec(),
    };
    if !current.is_empty() && !choices.iter().any(|(value, _)| value == current) {
        choices.insert(0, (current.to_owned(), current.to_owned()));
    }
    let unset = if matches!(key, "OfficialRating" | "CustomRating" | "Status" | "Video3DFormat") {
        t!("None")
    } else {
        t!("Default")
    };
    choices.insert(0, (String::new(), unset.into()));
    choices
}

pub(super) const AIR_DAYS: [(&str, &str); 7] = [
    ("Monday", texts!("Monday")),
    ("Tuesday", texts!("Tuesday")),
    ("Wednesday", texts!("Wednesday")),
    ("Thursday", texts!("Thursday")),
    ("Friday", texts!("Friday")),
    ("Saturday", texts!("Saturday")),
    ("Sunday", texts!("Sunday")),
];

/// The fields that a refresh can leave alone.
pub(super) const LOCKABLE: [(&str, &str); 9] = [
    ("Name", texts!("Title")),
    ("Overview", texts!("Overview")),
    ("Genres", texts!("Genres")),
    ("OfficialRating", texts!("Parental rating")),
    ("Cast", texts!("People")),
    ("Studios", texts!("Studios")),
    ("Tags", texts!("Tags")),
    ("ProductionLocations", texts!("Countries")),
    ("Runtime", texts!("Runtime")),
];

/// What somebody can have done for a title.
pub(super) fn person_kinds() -> Vec<(String, String)> {
    [
        ("Actor", t!("Actor")),
        ("GuestStar", t!("Guest star")),
        ("Director", t!("Director")),
        ("Writer", t!("Writer")),
        ("Producer", t!("Producer")),
        ("Creator", t!("Creator")),
        ("Composer", t!("Composer")),
        ("Conductor", t!("Conductor")),
        ("Lyricist", t!("Lyricist")),
        ("Arranger", t!("Arranger")),
        ("Engineer", t!("Engineer")),
        ("Mixer", t!("Mixer")),
        ("Remixer", t!("Remixer")),
        ("Artist", t!("Artist")),
        ("AlbumArtist", t!("Album artist")),
        ("Author", t!("Author")),
        ("Illustrator", t!("Illustrator")),
        ("Penciller", t!("Penciller")),
        ("Inker", t!("Inker")),
        ("Colorist", t!("Colorist")),
        ("Letterer", t!("Letterer")),
        ("CoverArtist", t!("Cover artist")),
        ("Editor", t!("Editor")),
        ("Translator", t!("Translator")),
        ("Narrator", t!("Narrator")),
        ("Unknown", t!("Unknown")),
    ]
    .map(|(value, name)| (value.to_owned(), name.to_owned()))
    .to_vec()
}

/// What stands in the fields for text of the form.
pub(super) struct Typed {
    /// Each with the text that the server has.
    pub(super) texts: Vec<(&'static str, Field, String, String)>,
    /// The numbers of the providers.
    pub(super) ids: Vec<(String, String)>,
    /// Name and role of the people in `admin_edits`.
    pub(super) people: Vec<[String; 2]>,
}

/// The title with everything that has changed. The error names the field that has no valid value.
fn edited(item: &Value, edits: &Map<String, Value>, typed: Typed) -> Result<Value, &'static str> {
    let mut edited = item.clone();
    if let Some(fields) = edited.as_object_mut() {
        fields.remove("Trickplay");
        fields.extend(edits.clone());
    }
    for (key, field, initial, text) in typed.texts {
        if text == initial {
            continue;
        }
        match field_value(&text, field) {
            Some(value) if key != "Name" || !value.is_null() => edited[key] = value,
            _ => return Err(key),
        }
    }
    for (key, text) in typed.ids {
        if !text.is_empty() {
            edited["ProviderIds"][key] = text.into();
        } else if let Some(ids) = edited["ProviderIds"].as_object_mut() {
            ids.remove(&key);
        }
    }
    if let Some(list) = edited["People"].as_array_mut() {
        for (person, [name, role]) in list.iter_mut().zip(typed.people) {
            person["Name"] = name.into();
            person["Role"] = role.into();
            person.as_object_mut().map(|p| p.remove("Row"));
        }
        list.retain(|person| person["Name"] != "");
    }
    Ok(edited)
}

impl Desktop {
    pub(super) fn add_person(&mut self) {
        if let Some(people) = self.content.admin_edits["People"].as_array_mut() {
            let next = people
                .iter()
                .filter_map(|p| p["Row"].as_u64())
                .max()
                .map_or(0, |n| n + 1);
            people.push(json!({"Row": next, "Type": "Actor"}));
        }
    }

    pub(super) fn save_metadata(&mut self, id: &str, typed: Typed, cx: &mut Context<Self>) {
        let edited = match edited(&self.content.server_data["Item"], &self.content.admin_edits, typed) {
            Ok(edited) => edited,
            Err(key) => {
                let kind = self.content.server_data["Item"]["Type"].as_str().unwrap_or_default();
                let mut fields = FIELDS.iter().filter(|(.., kinds)| has_field(kinds, kind));
                let label = fields
                    .find(|(_, own, ..)| *own == key)
                    .map_or(key, |(label, ..)| t(label));
                self.notice = t!("Check %{field}", field = label);
                return cx.notify();
            }
        };
        let path = format!("Items/{id}");
        self.server_action(cx, move |client| {
            client.request("POST", &path, &[], Some(&edited)).map(drop)
        });
    }

    pub(super) fn metadata_editor(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let generation = self.generation.load(std::sync::atomic::Ordering::Relaxed);
        let item = &self.content.server_data["Item"];
        let editor = &self.content.server_data["Editor"];
        let edits = &self.content.admin_edits;
        let mut view = self.item_page("metadata-editor", cx);
        if item.is_null() {
            return view
                .children(self.loading.then_some(t!("Loading...")))
                .into_any_element();
        }
        let row = |label: String| {
            div()
                .my_2()
                .flex()
                .items_center()
                .gap_3()
                .child(div().w(rems(12.)).flex_shrink_0().child(label))
        };
        let kind = item["Type"].as_str().unwrap_or_default();
        let mut inputs = Vec::new();
        let mut areas = Vec::new();
        for &(label, key, field, kinds) in FIELDS {
            let shown = has_field(kinds, kind);
            if !shown {
                continue;
            }
            if field == Field::Choice {
                let current = edits.get(key).unwrap_or(&item[key]).as_str().unwrap_or_default();
                let choices = field_choices(key, kind, editor, current);
                view = view.child(row(t(label).into()).child(Self::dropdown(
                    key.to_owned(),
                    choices,
                    current.to_owned(),
                    move |app, value: String| {
                        let value = if value.is_empty() { Value::Null } else { value.into() };
                        app.content.admin_edits.insert(key.into(), value);
                    },
                    cx,
                )));
                continue;
            }
            let initial = field_text(&item[key], field);
            let state = SharedString::from(format!("metadata-{generation}-{key}"));
            if matches!(field, Field::Area | Field::Lines | Field::Names) {
                let height = if field == Field::Area {
                    9.
                } else {
                    (initial.lines().count() as f32 * 1.5 + 1.).clamp(3., 12.)
                };
                let area = window.use_keyed_state(state, cx, |window, cx| {
                    TextareaState::new(window, cx).default_value(initial.clone())
                });
                view = view.child(
                    row(t(label).into()).items_start().child(
                        div()
                            .flex_1()
                            .child(Part::Field.on(Textarea::new(&area)).h(rems(height))),
                    ),
                );
                areas.push((key, field, initial, area));
            } else {
                let placeholder = match key {
                    "ForcedSortName" => item["SortName"].as_str().unwrap_or_default().to_owned(),
                    _ if field == Field::Date => t!("YYYY-MM-DD").into(),
                    _ => String::new(),
                };
                let input = window.use_keyed_state(state, cx, |window, cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(initial.clone())
                });
                view = view.child(row(t(label).into()).child(div().flex_1().child(Part::Field.on(Input::new(&input)))));
                inputs.push((key, field, admin::in_one_line(&initial), input));
            }
        }
        let mut ids = Vec::new();
        for info in editor["ExternalIdInfos"].as_array().into_iter().flatten() {
            let Some(key) = info["Key"].as_str() else { continue };
            let initial = item["ProviderIds"][key].as_str().unwrap_or_default().to_owned();
            let input = window.use_keyed_state(
                SharedString::from(format!("metadata-{generation}-id-{key}")),
                cx,
                |window, cx| InputState::new(window, cx).default_value(initial),
            );
            let name = [&info["Name"], &info["Type"]].map(|v| v.as_str().unwrap_or_default());
            view = view.child(
                row(t!("%{provider} ID", provider = name.join(" ").trim()))
                    .child(div().flex_1().child(Part::Field.on(Input::new(&input)))),
            );
            ids.push((key.to_owned(), input));
        }
        let toggles = |label: &'static str, key: &'static str, options: &[(&'static str, &'static str)]| {
            let selected = edits[key].as_array().cloned().unwrap_or_default();
            row(t(label).into())
                .items_start()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_4()
                        .children(options.iter().map(|&(value, name)| {
                            check_box(SharedString::from(format!("{key}-{value}")), t(name))
                                .checked(selected.iter().any(|v| v == value))
                                .on_click(cx.listener(move |app, on: &bool, _, cx| {
                                    if let Some(list) = app.content.admin_edits[key].as_array_mut() {
                                        list.retain(|v| v != value);
                                        if *on {
                                            list.push(value.into());
                                        }
                                    }
                                    cx.notify();
                                }))
                        })),
                )
        };
        if kind == "Series" {
            view = view.child(toggles(t!("Air days"), "AirDays", &AIR_DAYS));
        }
        let locked = edits["LockData"] == true;
        if !locked {
            view = view.child(toggles(texts!("Locked fields"), "LockedFields", &LOCKABLE));
        }
        view = view.child(
            row(t!("Lock all metadata").into()).child(Checkbox::new("lock-data").checked(locked).on_click(
                cx.listener(|app, on: &bool, _, cx| {
                    app.content.admin_edits.insert("LockData".into(), (*on).into());
                    cx.notify();
                }),
            )),
        );
        let mut people = Vec::new();
        if kind != "Person" {
            view = view.child(headed(Part::FormHeading, div().mt_5().mb_1().text_lg(), t!("People")));
            for person in edits["People"].as_array().into_iter().flatten() {
                let number = person["Row"].as_u64().unwrap_or_default();
                let [name, role] = [("Name", t!("Name")), ("Role", t!("Role"))].map(|(key, label)| {
                    let initial = person[key].as_str().unwrap_or_default().to_owned();
                    window.use_keyed_state(
                        SharedString::from(format!("metadata-{generation}-{key}-{number}")),
                        cx,
                        |window, cx| InputState::new(window, cx).placeholder(label).default_value(initial),
                    )
                });
                let choices = person_kinds();
                view = view.child(
                    div()
                        .my_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(Part::Field.on(Input::new(&name))))
                        .child(div().w(rems(9.)).flex_shrink_0().child(Self::dropdown(
                            format!("person-{number}"),
                            choices,
                            person["Type"].as_str().unwrap_or("Unknown").to_owned(),
                            move |app, value: String| {
                                let people = app.content.admin_edits["People"].as_array_mut();
                                if let Some(person) = people.into_iter().flatten().find(|p| p["Row"] == number) {
                                    person["Type"] = value.into();
                                }
                            },
                            cx,
                        )))
                        .child(div().flex_1().child(Part::Field.on(Input::new(&role))))
                        .child(button(("remove-person", number), t!("Remove")).on_click(cx.listener(
                            move |app, _, _, cx| {
                                if let Some(people) = app.content.admin_edits["People"].as_array_mut() {
                                    people.retain(|p| p["Row"] != number);
                                }
                                cx.notify();
                            },
                        ))),
                );
                people.push((name, role));
            }
            view = view.child(
                div().flex().child(
                    button("add-person", t!("Add person")).on_click(cx.listener(|app, _, _, cx| {
                        app.add_person();
                        cx.notify();
                    })),
                ),
            );
        }
        if self.loading {
            return view.child(t!("Saving...")).into_any_element();
        }
        let id = id.to_owned();
        view.child(
            div()
                .flex()
                .mt_5()
                .child(
                    button("save-metadata", t!("Save to server")).on_click(cx.listener(move |app, _, _, cx| {
                        let typed = Typed {
                            texts: inputs
                                .iter()
                                .map(|(key, field, initial, input)| {
                                    (*key, *field, initial.clone(), input.read(cx).value().to_string())
                                })
                                .chain(areas.iter().map(|(key, field, initial, area)| {
                                    (*key, *field, initial.clone(), area.read(cx).value().to_string())
                                }))
                                .collect(),
                            ids: ids
                                .iter()
                                .map(|(key, input)| (key.clone(), input.read(cx).value().trim().to_owned()))
                                .collect(),
                            people: people
                                .iter()
                                .map(|(name, role)| [name, role].map(|field| field.read(cx).value().trim().to_owned()))
                                .collect(),
                        };
                        app.save_metadata(&id, typed, cx);
                    })),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Field, Typed, edited, field_text, field_value};
    use serde_json::{Value, json};

    #[test]
    fn a_title_is_sent_with_everything_that_has_changed() {
        let item = json!({
            "Name": "Film", "ProductionYear": 2008, "Trickplay": {}, "ProviderIds": {"Imdb": "tt1", "Tmdb": "2"},
            "People": [{"Name": "Ann"}],
        });
        let edits = json!({"LockData": true, "People": [{"Row": 0, "Name": "Ann"}, {"Row": 1, "Type": "Actor"}]});
        let typed = |name: &str, year: &str| Typed {
            texts: vec![
                ("Name", Field::Text, "Film".into(), name.into()),
                ("ProductionYear", Field::Integer, "2008".into(), year.into()),
            ],
            ids: vec![("Imdb".into(), String::new()), ("Tmdb".into(), "3".into())],
            people: vec![["Ann Bell".into(), "Mara".into()], [String::new(), String::new()]],
        };
        let edit = |name: &str, year: &str| edited(&item, edits.as_object().unwrap(), typed(name, year));
        // Somebody without a name is not sent, and neither are the numbers that the form gives the people.
        let expected = json!({
            "Name": "Film", "ProductionYear": null, "ProviderIds": {"Tmdb": "3"}, "LockData": true,
            "People": [{"Name": "Ann Bell", "Role": "Mara"}],
        });
        assert_eq!(edit("Film", ""), Ok(expected));
        assert_eq!(edit(" ", "2008"), Err("Name"));
        assert_eq!(edit("Film", "soon"), Err("ProductionYear"));
    }

    #[test]
    fn metadata_fields_round_trip() {
        for (field, value, text) in [
            (
                Field::Names,
                json!([{"Name": "One"}, {"Name": "Two, Inc"}]),
                "One\nTwo, Inc",
            ),
            (Field::Lines, json!(["Drama", "Comedy"]), "Drama\nComedy"),
            (Field::Tagline, json!(["Short"]), "Short"),
            (Field::Date, json!("2008-04-10T00:00:00Z"), "2008-04-10"),
            (Field::Number, json!(6.5), "6.5"),
            (Field::Integer, json!(2008), "2008"),
            (Field::Text, Value::Null, ""),
        ] {
            assert_eq!(field_text(&value, field), text);
            assert_eq!(field_value(text, field), Some(value));
        }
        assert_eq!(field_value("2008-13-01", Field::Date), None);
        assert_eq!(field_value("NaN", Field::Number), None);
        assert_eq!(field_value("1.5", Field::Integer), None);
    }
}
