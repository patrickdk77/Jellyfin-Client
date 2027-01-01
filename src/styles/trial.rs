//! The look of a theme that does not have to be on, for the small pages that show it.
use super::*;

/// Whether a theme is loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    There,
    #[default]
    Loading,
    /// Something of it could not be loaded. The rest works.
    Failed(Vec<String>),
}

/// The look of a theme for a small page. Draw with it inside of `look::with`.
#[derive(Clone, Default)]
pub struct Small {
    pub look: Option<Rc<Look>>,
    pub state: State,
}

/// What was asked for: the themes, the colors of the user, the form of the device and its window.
type Wanted = (Vec<String>, Own, Form, css::Env);

/// What a theme does to the app, `None` for Kasafin, and the pictures that it has loaded.
type Made = (Option<look::Computed>, HashMap<Arc<str>, look::Picture>);

/// A theme that is only shown small. It does not have to be on.
pub(super) struct Trial {
    themes: ThemeStore,
    asked: Vec<String>,
    is_new: bool,
    is_busy: bool,
    is_shown: bool,
    made: Option<Wanted>,
    computed: Option<Made>,
    look: Option<Rc<Look>>,
}

impl Trial {
    fn problems(&self) -> Vec<String> {
        let loaded = self.themes.styles();
        loaded
            .problems
            .iter()
            .map(|p| format!("{}: {}", p.source, p.message))
            .collect()
    }

    /// Loads its style sheets from the Internet again.
    pub(super) fn refresh(&self) {
        self.themes.refresh();
    }

    pub(super) fn look(&self) -> Option<Rc<Look>> {
        self.look.clone()
    }

    fn new(themes: ThemeStore, asked: Vec<String>) -> Self {
        Self {
            themes,
            asked,
            is_new: true,
            is_busy: false,
            is_shown: true,
            made: None,
            computed: None,
            look: None,
        }
    }
}

/// The window for which a small page is made: the own one, or a usual one for another device.
fn small_env(form: Form, own: css::Env) -> css::Env {
    let (width, height) = match form {
        // Its small page is an upright phone, also on a tablet and on a phone on its side.
        Form::Phone => crate::preview::PHONE,
        _ if form == super::form() => return own,
        Form::Desktop | Form::Tv => (1920., 1080.),
    };
    css::Env { width, height, ..own }
}

impl Styles {
    /// The look that these themes would have, with the additions, the colors of the user and QuickCSS, whether they are on
    /// or not. A pixel of the web page is `scale` pixels large then. Ask in every frame in which it is shown, it is
    /// loaded only as long as somebody does. `None` stands for a theme that is not there yet.
    pub fn trial(&mut self, enabled: Vec<String>, scale: f32, form: Form, cx: &mut Context<Desktop>) -> Small {
        let own = self.own_colors(main_theme(&enabled));
        let settings = ThemeSettings {
            enabled: enabled.clone(),
            options: self.store.get().themes.options.clone(),
        };
        if self.trial.is_none() {
            let themes = match ThemeStore::open(self.store.dir(), settings.clone()) {
                Ok(themes) => themes,
                Err(error) => {
                    return Small {
                        look: None,
                        state: State::Failed(vec![error.to_string()]),
                    };
                }
            };
            let updates = themes.subscribe();
            cx.spawn(async move |this, cx| {
                while updates.recv_async().await.is_ok() {
                    let is_there = this.update(cx, |app, cx| {
                        if let Some(trial) = &mut app.styles.trial {
                            trial.is_new = true;
                            cx.notify();
                        }
                    });
                    if is_there.is_err() {
                        break;
                    }
                }
            })
            .detach();
            self.trial = Some(Trial::new(themes, enabled.clone()));
        }
        let env = small_env(form, self.web_window().0);
        let wanted = (enabled, own, form, env);
        let needs_look = |trial: &Trial| trial.look.as_ref().is_none_or(|look| look.scale() != scale);
        let fonts = self.trial.as_ref().is_some_and(needs_look).then(|| self.font_names());
        let plugins = self.plugins.clone();
        let known = self.font_files.clone();
        let Some(trial) = &mut self.trial else {
            return Small::default();
        };
        trial.is_shown = true;
        if trial.asked != wanted.0 {
            trial.asked.clone_from(&wanted.0);
            trial.themes.configure(settings);
        }
        let loaded = trial.themes.styles();
        let is_here = loaded.enabled == wanted.0;
        if is_here && !trial.is_busy && (trial.is_new || trial.made.as_ref() != Some(&wanted)) {
            (trial.is_new, trial.is_busy) = (false, true);
            let (_, own, form, env) = wanted.clone();
            let sheets = loaded.clone();
            let task = cx.background_spawn(async move {
                let engine = whole_engine(&sheets, &plugins);
                let is_plain = engine.is_none() && own == Own::default();
                let engine = engine.as_ref().unwrap_or(look::web());
                let computed = (!is_plain).then(|| look::Computed::new(engine, &env, form, own));
                (computed, read_fonts(&sheets, &known), pictures(&sheets.pictures))
            });
            let made = wanted.clone();
            cx.spawn(async move |this, cx| {
                let (computed, fonts, pictures) = task.await;
                let _ = this.update(cx, |app, cx| {
                    app.styles.take_fonts(fonts, cx);
                    let Some(trial) = &mut app.styles.trial else { return };
                    trial.is_busy = false;
                    trial.made = Some(made);
                    trial.computed = Some((computed, pictures));
                    let old = trial.look.take();
                    for image in old.iter().flat_map(|look| look.images()) {
                        cx.drop_image(image, None);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if let (Some((computed, pictures)), Some(fonts)) = (&trial.computed, fonts) {
            let look = computed.clone().map_or_else(Look::default, |computed| {
                let env = trial.made.as_ref().map(|(.., env)| *env).unwrap_or_default();
                Look::of(computed, env, scale, &fonts, pictures.clone())
            });
            let links = look.links().iter().map(|link| link.to_string()).collect();
            trial.themes.show_pictures(links);
            let old = trial.look.replace(Rc::new(look.at_scale(scale)));
            for image in old.iter().flat_map(|look| look.images()) {
                cx.drop_image(image, None);
            }
        }
        // Another variant of the same theme stands there until the new one is ready.
        let theme = |list: &[String]| main_theme(list).split('/').next().unwrap_or_default().to_owned();
        let is_same = trial
            .made
            .as_ref()
            .is_some_and(|(made, ..)| theme(made) == theme(&wanted.0));
        let problems = trial.problems();
        Small {
            look: trial.look.clone().filter(|_| is_same),
            state: match (is_here && !loaded.loading, problems.is_empty()) {
                (false, _) => State::Loading,
                (true, true) => State::There,
                (true, false) => State::Failed(problems),
            },
        }
    }

    /// What went wrong with the theme that is shown small.
    pub fn trial_problems(&self) -> Vec<String> {
        self.trial.as_ref().map(Trial::problems).unwrap_or_default()
    }

    /// Forgets the small look when no page has asked for it since the last frame.
    pub(super) fn end_trial(&mut self, cx: &mut App) {
        if self
            .trial
            .as_mut()
            .is_none_or(|trial| std::mem::take(&mut trial.is_shown))
        {
            return;
        }
        let look = self.trial.take().and_then(|trial| trial.look);
        for image in look.iter().flat_map(|look| look.images()) {
            cx.drop_image(image, None);
        }
    }
}
