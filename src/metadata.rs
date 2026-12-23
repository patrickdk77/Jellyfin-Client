use super::*;
use crate::ui::button;
use gpui_kit::component::{
    checkbox::Checkbox,
    input::{Input, Textarea, TextareaState},
};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
enum Field {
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

const FIELDS: &[(&str, &str, Field, &str)] = &[
    ("Title", "Name", Field::Text, ""),
    (
        "Original title",
        "OriginalTitle",
        Field::Text,
        "Movie Series Season Episode Trailer Video MusicVideo BoxSet Book",
    ),
    ("Sort title", "ForcedSortName", Field::Text, ""),
    ("Album", "Album", Field::Text, "Audio MusicVideo"),
    ("Album artists", "AlbumArtists", Field::Names, "Audio MusicAlbum"),
    ("Artists", "ArtistItems", Field::Names, "Audio MusicVideo"),
    ("Season number", "ParentIndexNumber", Field::Integer, "Episode"),
    ("Episode number", "IndexNumber", Field::Integer, "Episode"),
    ("Season number", "IndexNumber", Field::Integer, "Season"),
    ("Disc number", "ParentIndexNumber", Field::Integer, "Audio"),
    ("Track number", "IndexNumber", Field::Integer, "Audio"),
    (
        "Airs before season",
        "AirsBeforeSeasonNumber",
        Field::Integer,
        "Episode",
    ),
    ("Airs after season", "AirsAfterSeasonNumber", Field::Integer, "Episode"),
    (
        "Airs before episode",
        "AirsBeforeEpisodeNumber",
        Field::Integer,
        "Episode",
    ),
    ("Tagline", "Taglines", Field::Tagline, "Movie Series Trailer"),
    ("Overview", "Overview", Field::Area, ""),
    ("Status", "Status", Field::Choice, "Series"),
    ("Air time", "AirTime", Field::Text, "Series"),
    ("Release date", "PremiereDate", Field::Date, "!Person"),
    ("Born", "PremiereDate", Field::Date, "Person"),
    ("End date", "EndDate", Field::Date, "Series"),
    ("Died", "EndDate", Field::Date, "Person"),
    ("Birthplace", "ProductionLocations", Field::Lines, "Person"),
    ("Year", "ProductionYear", Field::Integer, "!Person"),
    ("Date added", "DateCreated", Field::Date, ""),
    ("Community rating", "CommunityRating", Field::Number, "!Person"),
    ("Critic rating", "CriticRating", Field::Number, "Movie Series Trailer"),
    ("Parental rating", "OfficialRating", Field::Choice, "!Person"),
    ("Custom rating", "CustomRating", Field::Choice, "!Person"),
    ("Display order", "DisplayOrder", Field::Choice, "Series BoxSet"),
    (
        "3D format",
        "Video3DFormat",
        Field::Choice,
        "Movie Episode Video MusicVideo Trailer",
    ),
    ("Genres", "Genres", Field::Lines, "!Person"),
    ("Studios", "Studios", Field::Names, "!Person"),
    ("Tags", "Tags", Field::Lines, ""),
    ("Countries", "ProductionLocations", Field::Lines, "Movie Series Trailer"),
    ("Metadata language", "PreferredMetadataLanguage", Field::Choice, ""),
    ("Metadata country", "PreferredMetadataCountryCode", Field::Choice, ""),
];

fn field_text(value: &Value, field: Field) -> String {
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

impl Desktop {
    pub(super) fn metadata_editor(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let generation = self.generation.load(std::sync::atomic::Ordering::Relaxed);
        let item = &self.content.server_data["Item"];
        let editor = &self.content.server_data["Editor"];
        let edits = &self.content.admin_edits;
        let mut view = div()
            .id(("metadata-editor", generation))
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_center()
                    .mb_4()
                    .child(button("back", "Back").on_click(cx.listener(|app, _, _, cx| app.back(cx))))
                    .child(
                        div()
                            .text_xl()
                            .flex_1()
                            .truncate()
                            .child(item["Name"].as_str().unwrap_or_default().to_owned()),
                    ),
            );
        if item.is_null() {
            return view.children(self.loading.then_some("Loading...")).into_any_element();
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
            let shown = match kinds.strip_prefix('!') {
                Some(hidden) => hidden != kind,
                None => kinds.is_empty() || kinds.split(' ').any(|k| k == kind),
            };
            if !shown {
                continue;
            }
            if field == Field::Choice {
                let current = edits.get(key).unwrap_or(&item[key]).as_str().unwrap_or_default();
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
                        .map(|v| (v.to_owned(), v.to_owned()))
                        .to_vec(),
                    "Video3DFormat" => [
                        ("HalfSideBySide", "Half side by side"),
                        ("FullSideBySide", "Full side by side"),
                        ("HalfTopAndBottom", "Half top and bottom"),
                        ("FullTopAndBottom", "Full top and bottom"),
                        ("MVC", "MVC"),
                    ]
                    .map(|(v, name)| (v.to_owned(), name.to_owned()))
                    .to_vec(),
                    _ if kind == "BoxSet" => [("SortName", "Title"), ("PremiereDate", "Release date")]
                        .map(|(v, name)| (v.to_owned(), name.to_owned()))
                        .to_vec(),
                    _ => [
                        ("originalAirDate", "Original air date"),
                        ("absolute", "Absolute"),
                        ("dvd", "DVD"),
                        ("digital", "Digital"),
                        ("storyArc", "Story arc"),
                        ("production", "Production"),
                        ("tv", "TV"),
                    ]
                    .map(|(v, name)| (v.to_owned(), name.to_owned()))
                    .to_vec(),
                };
                if !current.is_empty() && !choices.iter().any(|(value, _)| value == current) {
                    choices.insert(0, (current.to_owned(), current.to_owned()));
                }
                let unset = if matches!(key, "OfficialRating" | "CustomRating" | "Status" | "Video3DFormat") {
                    "None"
                } else {
                    "Default"
                };
                choices.insert(0, (String::new(), unset.into()));
                view = view.child(row(label.into()).child(Self::dropdown(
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
                    row(label.into())
                        .items_start()
                        .child(div().flex_1().child(Textarea::new(&area).h(rems(height)))),
                );
                areas.push((key, field, initial, area));
            } else {
                let placeholder = match key {
                    "ForcedSortName" => item["SortName"].as_str().unwrap_or_default().to_owned(),
                    _ if field == Field::Date => "YYYY-MM-DD".into(),
                    _ => String::new(),
                };
                let input = window.use_keyed_state(state, cx, |window, cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(initial.clone())
                });
                view = view.child(row(label.into()).child(div().flex_1().child(Input::new(&input))));
                inputs.push((label, key, field, initial, input));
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
            view = view
                .child(row(name.join(" ").trim().to_owned() + " ID").child(div().flex_1().child(Input::new(&input))));
            ids.push((key.to_owned(), input));
        }
        let toggles = |label: &'static str, key: &'static str, options: &[(&'static str, &'static str)]| {
            let selected = edits[key].as_array().cloned().unwrap_or_default();
            row(label.into())
                .items_start()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_4()
                        .children(options.iter().map(|&(value, name)| {
                            Checkbox::new(SharedString::from(format!("{key}-{value}")))
                                .label(name)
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
            view = view.child(toggles(
                "Air days",
                "AirDays",
                &[
                    ("Monday", "Monday"),
                    ("Tuesday", "Tuesday"),
                    ("Wednesday", "Wednesday"),
                    ("Thursday", "Thursday"),
                    ("Friday", "Friday"),
                    ("Saturday", "Saturday"),
                    ("Sunday", "Sunday"),
                ],
            ));
        }
        let locked = edits["LockData"] == true;
        if !locked {
            view = view.child(toggles(
                "Locked fields",
                "LockedFields",
                &[
                    ("Name", "Title"),
                    ("Overview", "Overview"),
                    ("Genres", "Genres"),
                    ("OfficialRating", "Parental rating"),
                    ("Cast", "People"),
                    ("Studios", "Studios"),
                    ("Tags", "Tags"),
                    ("ProductionLocations", "Countries"),
                    ("Runtime", "Runtime"),
                ],
            ));
        }
        view = view.child(
            row("Lock all metadata".into()).child(Checkbox::new("lock-data").checked(locked).on_click(cx.listener(
                |app, on: &bool, _, cx| {
                    app.content.admin_edits.insert("LockData".into(), (*on).into());
                    cx.notify();
                },
            ))),
        );
        let mut people = Vec::new();
        if kind != "Person" {
            view = view.child(div().mt_5().mb_1().text_lg().child("People"));
            for person in edits["People"].as_array().into_iter().flatten() {
                let number = person["Row"].as_u64().unwrap_or_default();
                let [name, role] = ["Name", "Role"].map(|key| {
                    let initial = person[key].as_str().unwrap_or_default().to_owned();
                    window.use_keyed_state(
                        SharedString::from(format!("metadata-{generation}-{key}-{number}")),
                        cx,
                        |window, cx| InputState::new(window, cx).placeholder(key).default_value(initial),
                    )
                });
                let choices = [
                    ("Actor", "Actor"),
                    ("GuestStar", "Guest star"),
                    ("Director", "Director"),
                    ("Writer", "Writer"),
                    ("Producer", "Producer"),
                    ("Creator", "Creator"),
                    ("Composer", "Composer"),
                    ("Conductor", "Conductor"),
                    ("Lyricist", "Lyricist"),
                    ("Arranger", "Arranger"),
                    ("Engineer", "Engineer"),
                    ("Mixer", "Mixer"),
                    ("Remixer", "Remixer"),
                    ("Artist", "Artist"),
                    ("AlbumArtist", "Album artist"),
                    ("Author", "Author"),
                    ("Illustrator", "Illustrator"),
                    ("Penciller", "Penciller"),
                    ("Inker", "Inker"),
                    ("Colorist", "Colorist"),
                    ("Letterer", "Letterer"),
                    ("CoverArtist", "Cover artist"),
                    ("Editor", "Editor"),
                    ("Translator", "Translator"),
                    ("Narrator", "Narrator"),
                    ("Unknown", "Unknown"),
                ]
                .map(|(value, name)| (value.to_owned(), name.to_owned()))
                .to_vec();
                view = view.child(
                    div()
                        .my_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(Input::new(&name)))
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
                        .child(div().flex_1().child(Input::new(&role)))
                        .child(button(("remove-person", number), "Remove").on_click(cx.listener(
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
                    button("add-person", "Add person").on_click(cx.listener(|app, _, _, cx| {
                        if let Some(people) = app.content.admin_edits["People"].as_array_mut() {
                            let next = people
                                .iter()
                                .filter_map(|p| p["Row"].as_u64())
                                .max()
                                .map_or(0, |n| n + 1);
                            people.push(json!({"Row": next, "Type": "Actor"}));
                        }
                        cx.notify();
                    })),
                ),
            );
        }
        if self.loading {
            return view.child("Saving...").into_any_element();
        }
        let id = id.to_owned();
        view.child(
            div()
                .flex()
                .mt_5()
                .child(
                    button("save-metadata", "Save to server").on_click(cx.listener(move |app, _, _, cx| {
                        let mut edited = app.content.server_data["Item"].clone();
                        if let Some(fields) = edited.as_object_mut() {
                            fields.remove("Trickplay");
                            fields.extend(app.content.admin_edits.clone());
                        }
                        for (label, key, field, initial, input) in &inputs {
                            let text = input.read(cx).value().to_string();
                            if &text == initial {
                                continue;
                            }
                            match field_value(&text, *field) {
                                Some(value) if *key != "Name" || !value.is_null() => edited[key] = value,
                                _ => {
                                    app.notice = format!("Check {label}");
                                    cx.notify();
                                    return;
                                }
                            }
                        }
                        for (key, field, initial, area) in &areas {
                            let text = area.read(cx).value().to_string();
                            if &text != initial {
                                edited[key] = field_value(&text, *field).unwrap_or_default();
                            }
                        }
                        for (key, input) in &ids {
                            let text = input.read(cx).value().trim().to_owned();
                            if !text.is_empty() {
                                edited["ProviderIds"][key] = text.into();
                            } else if let Some(ids) = edited["ProviderIds"].as_object_mut() {
                                ids.remove(key);
                            }
                        }
                        if let Some(list) = edited["People"].as_array_mut() {
                            for (person, (name, role)) in list.iter_mut().zip(&people) {
                                person["Name"] = name.read(cx).value().trim().into();
                                person["Role"] = role.read(cx).value().trim().into();
                                person.as_object_mut().map(|p| p.remove("Row"));
                            }
                            list.retain(|person| person["Name"] != "");
                        }
                        let path = format!("Items/{id}");
                        app.server_action(cx, move |client| {
                            client.request("POST", &path, &[], Some(&edited)).map(drop)
                        });
                    })),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Field, field_text, field_value};
    use serde_json::{Value, json};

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
