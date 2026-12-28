use super::*;
use gpui_kit::{
    assets::IconName,
    component::{Icon, tooltip::Tooltip},
};
use jfc_core::{
    api::{ImageKind, ImageOptions},
    store::EpisodeArtwork,
};

enum Photo {
    Loading { _task: Task<()> },
    Ready(Arc<Image>),
    Failed,
}

pub(super) struct Photos {
    pub(super) items: Vec<Item>,
    index: usize,
    images: HashMap<String, Photo>,
    zoom: f32,
    pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
    swipe: Option<Pixels>,
    pub(super) controls: bool,
    hide: Task<()>,
    pub(super) slideshow: Option<(player::Awake, Task<()>)>,
    _rest: Task<()>,
    fullscreen: bool,
}

impl Photos {
    pub(super) fn current(&self) -> &Item {
        &self.items[self.index]
    }

    fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, view: Size<Pixels>) {
        let zoom = zoom.clamp(1., 8.);
        let from = at - point(view.width / 2., view.height / 2.);
        self.pan = from - (from - self.pan) * (zoom / self.zoom);
        self.zoom = zoom;
    }
}

impl Desktop {
    pub(super) fn open_photos(
        &mut self,
        mut items: Vec<Item>,
        id: &str,
        playing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else { return };
        self.close_photos(cx);
        self.focus.focus(window, cx);
        self.steer = false;
        let shown = items.len();
        items.retain(|item| item.kind == "Photo");
        let rest = match &self.page {
            Page::Library(parent, _, options) if !playing && self.content.total > shown => {
                let (parent, options) = (parent.clone(), options.clone());
                let task = cx.background_spawn(async move {
                    let mut items = Vec::new();
                    loop {
                        let page = client.page(options.path(), &options.query(&parent, items.len()))?;
                        let done = page.items.is_empty();
                        items.extend(page.items);
                        if done || items.len() >= page.total_record_count as usize {
                            items.retain(|item| item.kind == "Photo");
                            return jfc_core::api::Result::Ok(items);
                        }
                    }
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |app, cx| {
                        let Some(photos) = &mut app.photos else { return };
                        match result {
                            Ok(items) => {
                                let id = &photos.items[photos.index].id;
                                if let Some(index) = items.iter().position(|item| item.id == *id) {
                                    photos.index = index;
                                    photos.items = items;
                                    app.load_photos(cx);
                                }
                            }
                            Err(e) => app.notice = e.to_string(),
                        }
                        cx.notify();
                    });
                })
            }
            _ => Task::ready(()),
        };
        self.photos = Some(Photos {
            index: items.iter().position(|item| item.id == id).unwrap_or_default(),
            items,
            images: HashMap::new(),
            zoom: 1.,
            pan: Point::default(),
            drag: None,
            swipe: None,
            controls: true,
            hide: Task::ready(()),
            slideshow: None,
            _rest: rest,
            fullscreen: window.is_fullscreen(),
        });
        self.load_photos(cx);
        self.show_photo_controls(cx);
        if playing {
            self.photo_key("space", window, cx);
        }
    }

    pub(super) fn close_photos(&mut self, cx: &mut Context<Self>) {
        for photo in self
            .photos
            .take()
            .into_iter()
            .flat_map(|photos| photos.images.into_values())
        {
            if let Photo::Ready(image) = photo {
                image.remove_asset(cx);
            }
        }
    }

    pub(super) fn show_photo_controls(&mut self, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        photos.controls = true;
        photos.hide = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(photos) = &mut app.photos {
                    photos.controls = false;
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    fn load_photos(&mut self, cx: &mut Context<Self>) {
        let Some(client) = &self.client else { return };
        let Some(photos) = &mut self.photos else { return };
        let count = photos.items.len();
        let near = [0, 1, count - 1].map(|step| &photos.items[(photos.index + step) % count]);
        photos.images.retain(|id, photo| {
            let keep = near.iter().any(|item| item.id == *id);
            if !keep && let Photo::Ready(image) = photo {
                image.clone().remove_asset(cx);
            }
            keep
        });
        for item in near {
            if photos.images.contains_key(&item.id) {
                continue;
            }
            let url = client.image_url(
                &item.id,
                ImageKind::Primary,
                &ImageOptions {
                    tag: item.image_tags.get("Primary").cloned(),
                    max_width: Some(3840),
                    max_height: Some(3840),
                    format: Some("Jpg".into()),
                    quality: Some(92),
                    ..Default::default()
                },
            );
            let (client, dir, id) = (client.clone(), self.cache_dir.clone(), item.id.clone());
            let task = cx.background_spawn(async move { cache::artwork(&dir, &client, &url.ok()?) });
            let task = cx.spawn(async move |this, cx| {
                let image = task.await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(photos) = &mut app.photos {
                        photos.images.insert(id, image.map_or(Photo::Failed, Photo::Ready));
                        cx.notify();
                    }
                });
            });
            photos.images.insert(item.id.clone(), Photo::Loading { _task: task });
        }
    }

    fn turn_photo(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        photos.index = index % photos.items.len();
        photos.zoom = 1.;
        photos.pan = Point::default();
        photos.drag = None;
        if let Some((_, timer)) = &mut photos.slideshow {
            *timer = Self::photo_timer(cx);
        }
        self.load_photos(cx);
        cx.notify();
    }

    fn photo_timer(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let turned = this.update(cx, |app, cx| {
                    let Some(photos) = &app.photos else { return };
                    if !matches!(
                        photos.images.get(&photos.items[photos.index].id),
                        Some(Photo::Loading { .. })
                    ) {
                        app.turn_photo(photos.index + 1, cx);
                    }
                });
                if turned.is_err() {
                    break;
                }
            }
        })
    }

    pub(super) fn photo_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        let (index, count) = (photos.index, photos.items.len());
        match key {
            "left" => self.turn_photo(index + count - 1, cx),
            "right" => self.turn_photo(index + 1, cx),
            "=" | "+" | "-" => {
                let view = window.viewport_size();
                let zoom = photos.zoom * if key == "-" { 0.8 } else { 1.25 };
                photos.zoom_to(zoom, point(view.width / 2., view.height / 2.), view);
            }
            "home" => self.turn_photo(0, cx),
            "end" => self.turn_photo(count - 1, cx),
            "space" if count > 1 => {
                photos.slideshow = match photos.slideshow {
                    Some(_) => None,
                    None => Some((player::stay_awake(true), Self::photo_timer(cx))),
                };
            }
            "favorite" => {
                let item = &photos.items[index];
                let (id, value) = (item.id.clone(), !item.user_data.is_favorite);
                self.change_flag(id, true, value, cx);
            }
            "download" => {
                let item = photos.items[index].clone();
                self.media_action("Download", vec![item], false, window, cx);
            }
            "f" | "f11" => window.toggle_fullscreen(),
            "escape" | "info" => {
                if window.is_fullscreen() != photos.fullscreen {
                    window.toggle_fullscreen();
                }
                let id = photos.items[index].id.clone();
                self.close_photos(cx);
                if key == "info" {
                    self.open(id, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn photo_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let photos = self.photos.as_mut()?;
        let item = &photos.items[photos.index];
        let mut current = None;
        for (id, photo) in &photos.images {
            if let Photo::Ready(image) = photo {
                let image = image.clone().use_render_image(window, cx);
                if *id == item.id {
                    current = image;
                }
            }
        }
        let view = window.viewport_size();
        let picture = if let Some(image) = current {
            let size = image.size(0).map(|side| side.0 as f32);
            let fit = (f32::from(view.width) / size.width).min(f32::from(view.height) / size.height) * photos.zoom;
            let spare = point(
                ((px(size.width * fit) - view.width) / 2.).max(px(0.)),
                ((px(size.height * fit) - view.height) / 2.).max(px(0.)),
            );
            photos.pan.x = photos.pan.x.clamp(-spare.x, spare.x);
            photos.pan.y = photos.pan.y.clamp(-spare.y, spare.y);
            Some(img(image))
        } else {
            let client = self.client.as_ref()?;
            [true, false]
                .into_iter()
                .filter_map(|wide| browse::artwork(client, item, wide, EpisodeArtwork::Still))
                .find_map(|url| self.images.get(&url)?.clone())
                .map(img)
        };
        let failed = matches!(photos.images.get(&item.id), Some(Photo::Failed));
        let mut stage = div()
            .id("photo")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(black())
            .text_color(white())
            .on_click(cx.listener(|app, event: &ClickEvent, window, cx| {
                if event.click_count() == 2
                    && let Some(photos) = &mut app.photos
                {
                    let zoom = if photos.zoom > 1. { 1. } else { 2.5 };
                    photos.zoom_to(zoom, event.position(), window.viewport_size());
                }
                app.show_photo_controls(cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, event: &MouseDownEvent, _, _| {
                    if let Some(photos) = &mut app.photos {
                        photos.drag = Some(event.position);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                if let Some(photos) = &mut app.photos {
                    photos.drag = photos.drag.filter(|_| event.pressed_button == Some(MouseButton::Left));
                    if let Some(from) = &mut photos.drag {
                        photos.pan += event.position - *from;
                        *from = event.position;
                    }
                }
                app.show_photo_controls(cx);
            }))
            .on_scroll(cx.listener(|app, event: &ScrollEvent, window, cx| {
                let Some(photos) = &mut app.photos else { return };
                match event.delta {
                    ScrollDelta::Lines(delta) => {
                        let zoom = photos.zoom * 1.08_f32.powf(delta.y.clamp(-3., 3.));
                        photos.zoom_to(zoom, event.position, window.viewport_size());
                    }
                    ScrollDelta::Pixels(delta) if photos.zoom > 1. => photos.pan += delta,
                    ScrollDelta::Pixels(delta) => {
                        if event.touch_phase == TouchPhase::Started {
                            photos.swipe = Some(px(0.));
                        }
                        if let Some(moved) = &mut photos.swipe {
                            *moved += delta.x;
                            let key = if *moved > px(0.) { "left" } else { "right" };
                            if moved.abs() > px(60.) {
                                photos.swipe = None;
                                app.photo_key(key, window, cx);
                            }
                        }
                    }
                }
                cx.notify();
            }))
            .on_pinch(cx.listener(|app, event: &PinchEvent, window, cx| {
                if let Some(photos) = &mut app.photos {
                    let zoom = photos.zoom * (1. + event.delta);
                    photos.zoom_to(zoom, event.position, window.viewport_size());
                    cx.notify();
                }
            }))
            .children(picture.map(|image| {
                image
                    .flex_shrink_0()
                    .relative()
                    .left(photos.pan.x)
                    .top(photos.pan.y)
                    .w(relative(photos.zoom))
                    .h(relative(photos.zoom))
                    .object_fit(ObjectFit::Contain)
            }))
            .when(failed, |d| {
                d.child(div().absolute().child(t!("Could not load this photo")))
            });
        if photos.controls {
            let control = |key: &'static str, icon: IconName, label: &'static str| {
                div()
                    .id(key)
                    .size_10()
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(0xffffff30)))
                    .child(Icon::new(icon).size_5())
                    .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.photo_key(key, window, cx);
                        app.show_photo_controls(cx);
                    }))
            };
            let many = photos.items.len() > 1;
            let favorite = item.user_data.is_favorite;
            stage = stage
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .p_3()
                        .map(clear_top)
                        .bg(rgba(0x090b10cc))
                        .child(control("escape", IconName::ArrowLeft, t!("Back")))
                        .child(div().flex_1().min_w_0().truncate().text_lg().child(item.name.clone()))
                        .when(many, |d| {
                            let playing = photos.slideshow.is_some();
                            d.child(t!(
                                "%{number} of %{count}",
                                number = photos.index + 1,
                                count = photos.items.len()
                            ))
                            .child(control(
                                "space",
                                if playing { IconName::Pause } else { IconName::Play },
                                if playing {
                                    t!("Pause slideshow")
                                } else {
                                    t!("Play slideshow")
                                },
                            ))
                        })
                        .child(
                            control(
                                "favorite",
                                if favorite { IconName::StarFill } else { IconName::Star },
                                if favorite {
                                    t!("Remove from favorites")
                                } else {
                                    t!("Add to favorites")
                                },
                            )
                            .when(favorite, |d| d.text_color(rgb(0xffcf57))),
                        )
                        .when(can_download(), |d| {
                            d.child(control("download", IconName::Download, t!("Download")))
                        })
                        .child(control("info", IconName::Info, t!("Details")))
                        .when(!cfg!(mobile), |d| {
                            d.child(if window.is_fullscreen() {
                                control("f11", IconName::Minimize, t!("Exit fullscreen"))
                            } else {
                                control("f11", IconName::Maximize, t!("Fullscreen"))
                            })
                        }),
                )
                .when(many, |d| {
                    d.child(
                        control("left", IconName::ChevronLeft, t!("Previous"))
                            .absolute()
                            .left_3()
                            .bg(rgba(0x090b10cc)),
                    )
                    .child(
                        control("right", IconName::ChevronRight, t!("Next"))
                            .absolute()
                            .right_3()
                            .bg(rgba(0x090b10cc)),
                    )
                });
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .child(stage)
                .children(self.media_bar(cx))
                .when(!self.notice.is_empty(), |d| {
                    d.child(
                        div()
                            .id("photo-notice")
                            .px_5()
                            .py_2()
                            .bg(rgb(0x202124))
                            .child(self.notice.clone())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.notice.clear();
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }
}
