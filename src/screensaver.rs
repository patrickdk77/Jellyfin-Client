use super::*;
use jfc_core::{
    api::{ImageKind, ImageOptions, ItemsQuery},
    store::Screensaver,
};
use std::time::Instant;

pub(super) struct Showing {
    logo: Arc<Image>,
    pictures: Vec<(Arc<Image>, String)>,
    step: usize,
    _turn: Task<()>,
}

impl Desktop {
    pub(super) fn screensaver_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let settings = self.store.get();
        let ui = &settings.ui;
        if ui.screensaver == Screensaver::None
            || self.photos.is_some()
            || self.reader.is_some()
            || self.video.as_ref().is_some_and(Video::showing_video)
        {
            self.wake(cx);
            return;
        }
        if self.screensaver.is_some() {
            return;
        }
        if !window.is_window_active() {
            self.idle = Instant::now();
        }
        if self.idle.elapsed() < Duration::from_secs(ui.screensaver_time) {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let dir = self.cache_dir.clone();
        let backdrops = ui.screensaver == Screensaver::Backdrops;
        let interval = Duration::from_secs(ui.backdrop_screensaver_interval.max(1));
        self.screensaver = Some(Showing {
            logo: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                include_bytes!("../assets/jellyfin.svg").to_vec(),
            )),
            pictures: Vec::new(),
            step: 0,
            _turn: cx.spawn(async move |this, cx| {
                let items = if backdrops {
                    let client = client.clone();
                    cx.background_spawn(async move {
                        client.items(&ItemsQuery {
                            types: ["Movie", "Series", "MusicArtist"].map(str::to_owned).to_vec(),
                            sort_by: vec!["Random".into()],
                            recursive: true,
                            limit: Some(200),
                            extra: vec![("imageTypes".into(), "Backdrop".into())],
                            ..Default::default()
                        })
                    })
                    .await
                    .map(|page| page.items)
                    .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let single = items.len() == 1;
                let mut items = items.into_iter().cycle();
                loop {
                    let picture = if let Some(item) = items.next() {
                        let (client, dir) = (client.clone(), dir.clone());
                        cx.background_spawn(async move {
                            let url = client.image_url(
                                &item.id,
                                ImageKind::Backdrop,
                                &ImageOptions {
                                    tag: item.backdrop_image_tags.first().cloned(),
                                    max_width: Some(1920),
                                    format: Some("Jpg".into()),
                                    quality: Some(88),
                                    ..Default::default()
                                },
                            );
                            Some((cache::artwork(&dir, &client, &url.ok()?)?, item.name.clone()))
                        })
                        .await
                    } else {
                        None
                    };
                    let shown = this.update(cx, |app, cx| {
                        let Some(showing) = &mut app.screensaver else { return };
                        showing.step += 1;
                        showing.pictures.extend(picture);
                        if showing.pictures.len() > 2 {
                            showing.pictures.remove(0).0.remove_asset(cx);
                        }
                        cx.notify();
                    });
                    if shown.is_err() || single {
                        break;
                    }
                    cx.background_executor().timer(interval).await;
                }
            }),
        });
        cx.notify();
    }

    pub(super) fn wake(&mut self, cx: &mut Context<Self>) -> bool {
        self.idle = Instant::now();
        let Some(showing) = self.screensaver.take() else {
            return false;
        };
        showing.logo.remove_asset(cx);
        for (picture, _) in showing.pictures {
            picture.remove_asset(cx);
        }
        cx.notify();
        true
    }

    pub(super) fn screensaver_view(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let input = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event({
                    let app = app.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            let _ = app.update(cx, |app, cx| {
                                if app.pointer.replace(event.position) != Some(event.position) {
                                    app.wake(cx);
                                }
                            });
                        }
                    }
                });
                window.on_mouse_event({
                    let app = app.clone();
                    move |_: &MouseDownEvent, phase, _, cx| {
                        if phase.capture() && app.update(cx, |app, cx| app.wake(cx)).unwrap_or_default() {
                            cx.stop_propagation();
                        }
                    }
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase.capture() && app.update(cx, |app, cx| app.wake(cx)).unwrap_or_default() {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_0();
        let cover = self.screensaver.as_ref().map(|showing| {
            let cover = div().absolute().inset_0().bg(black()).text_color(white());
            let cover = if let Some((_, name)) = showing.pictures.last() {
                cover
                    .children(showing.pictures.iter().map(|(picture, _)| {
                        img(picture.clone())
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                    }))
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w_full()
                            .px_8()
                            .pt_16()
                            .pb_6()
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(rgba(0x00000000), 0.),
                                linear_color_stop(rgba(0x000000b0), 1.),
                            ))
                            .text_2xl()
                            .truncate()
                            .child(name.clone()),
                    )
            } else {
                let side = window.rem_size() * 9.;
                let room = window.viewport_size();
                let step = showing.step as f32;
                cover.child(
                    img(showing.logo.clone())
                        .absolute()
                        .left((room.width - side) * (0.5 + step * 0.618).fract())
                        .top((room.height - side) * (0.5 + step * 0.755).fract())
                        .size(side),
                )
            };
            deferred(cover).with_priority(usize::MAX)
        });
        div().absolute().inset_0().child(input).children(cover)
    }
}
