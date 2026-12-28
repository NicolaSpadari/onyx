use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, assets::IconName, div,
    prelude::FluentBuilder as _,
};

use crate::{
    login,
    settings::{Auth, Features, Scale, Settings, parse_repo},
    store::Store,
};

type FeatureField = fn(&mut Features) -> &mut bool;

const FEATURES: [(&str, FeatureField); 10] = [
    ("Actions runs", |features| &mut features.runs),
    ("Current job and step", |features| {
        &mut features.job_progress
    }),
    ("Duration bars and success rate", |features| {
        &mut features.history
    }),
    ("Pull requests", |features| &mut features.pulls),
    ("Issues", |features| &mut features.issues),
    ("Latest release", |features| &mut features.releases),
    ("Local checkout", |features| &mut features.local),
    ("API quota", |features| &mut features.quota),
    ("Notify when a run ends", |features| {
        &mut features.notifications
    }),
    ("Active count in the menu bar", |features| {
        &mut features.menu_bar_count
    }),
];

pub struct Preferences {
    store: Entity<Store>,
    token: Entity<InputState>,
    repo: Entity<InputState>,
    branches: Entity<InputState>,
    local_root: Entity<InputState>,
    invalid_repo: bool,
    starts_at_login: bool,
    _subscriptions: Vec<Subscription>,
}

impl Preferences {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = store.read(cx).settings().clone();
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Personal access token")
        });
        let repo = cx.new(|cx| InputState::new(window, cx).placeholder("owner/name or GitHub URL"));
        let branches = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.deploy_branches.join(", "))
        });
        let local_root = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("~/Projects")
                .default_value(settings.local_root)
        });
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&repo, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_repo(window, cx);
                }
            }),
            cx.subscribe_in(&token, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_token(window, cx);
                }
            }),
            cx.subscribe(&branches, |this, input, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let branches = input
                        .read(cx)
                        .value()
                        .split(',')
                        .map(|branch| branch.trim().to_string())
                        .filter(|branch| !branch.is_empty())
                        .collect();
                    this.change(cx, |settings| settings.deploy_branches = branches);
                }
            }),
            cx.subscribe(&local_root, |this, input, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let root = input.read(cx).value().trim().to_string();
                    this.change(cx, |settings| settings.local_root = root);
                }
            }),
        ];
        Self {
            store,
            token,
            repo,
            branches,
            local_root,
            invalid_repo: false,
            starts_at_login: login::enabled(),
            _subscriptions: subscriptions,
        }
    }

    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        self.store.update(cx, |store, cx| store.change(cx, edit));
    }

    fn add_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repo = parse_repo(&self.repo.read(cx).value());
        self.invalid_repo = repo.is_none();
        if let Some(repo) = repo {
            self.repo
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.change(cx, |settings| {
                if !settings.repos.contains(&repo) {
                    settings.repos.push(repo);
                }
            });
        }
        cx.notify();
    }

    fn save_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.token.read(cx).value().trim().to_string();
        if token.is_empty() {
            return;
        }
        self.token
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.store
            .update(cx, |store, cx| store.save_token(&token, cx));
    }

    fn account(&self, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let auth = store.settings().auth.clone();
        let mut choices: Vec<(SharedString, Auth)> =
            vec![("Active gh login".into(), Auth::Gh(None))];
        for account in &store.gh_accounts {
            choices.push((account.clone().into(), Auth::Gh(Some(account.clone()))));
        }
        choices.push(("Token".into(), Auth::Token));
        section("Account", cx)
            .child(hint(
                "Onyx uses your GitHub CLI login. Run `gh auth login` in a terminal to add one.",
                cx,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(choices.into_iter().map(|(label, value)| {
                        let selected = auth == value;
                        choice(label.clone(), label, selected, cx, move |settings| {
                            settings.auth = value.clone();
                        })
                    })),
            )
            .when(auth == Auth::Token, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.token).small()))
                        .child(
                            Button::new("save-token")
                                .small()
                                .label("Save in Keychain")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_token(window, cx);
                                })),
                        ),
                )
            })
    }

    fn repositories(&self, cx: &mut Context<Self>) -> Div {
        let repos = self.store.read(cx).settings().repos.clone();
        section("Repositories", cx)
            .children(repos.into_iter().enumerate().map(|(index, repo)| {
                let removed = repo.clone();
                h_flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().child(repo.clone()))
                    .child(
                        Button::new(SharedString::from(format!("up-{repo}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowUp)
                            .tooltip("Move up")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(cx, |settings| {
                                    settings.repos.swap(index, index.saturating_sub(1));
                                });
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-{repo}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .tooltip("Remove")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(cx, |settings| {
                                    settings.repos.retain(|repo| *repo != removed);
                                });
                            })),
                    )
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.repo).small()))
                    .child(
                        Button::new("add-repo")
                            .small()
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_repo(window, cx);
                            })),
                    ),
            )
            .when(self.invalid_repo, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child("Write it as owner/name."),
                )
            })
    }

    fn features(&self, cx: &mut Context<Self>) -> Div {
        let mut features = self.store.read(cx).settings().features;
        let presets = Features::PRESETS.map(|(label, preset)| {
            choice(label.into(), label.into(), features == preset, cx, {
                move |settings| settings.features = preset
            })
        });
        let custom = Features::PRESETS
            .iter()
            .all(|(_, preset)| *preset != features);
        section("Show", cx)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(presets)
                    .when(custom, |this| {
                        // Tells that the toggles match no preset; there is nothing to apply.
                        this.child(choice("Custom".into(), "Custom".into(), true, cx, |_| {}))
                    }),
            )
            .children(FEATURES.map(|(label, field)| {
                Switch::new(label)
                    .small()
                    .label(label)
                    .checked(*field(&mut features))
                    .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                        this.change(cx, |settings| *field(&mut settings.features) = *checked);
                    }))
            }))
            .when(features.local, |this| {
                this.child(hint("Folder with your checkouts", cx))
                    .child(Input::new(&self.local_root).small())
            })
    }

    fn filter(&self, cx: &mut Context<Self>) -> Div {
        let deploys_only = self.store.read(cx).settings().deploys_only;
        section("Filter", cx)
            .child(
                Switch::new("deploys-only")
                    .small()
                    .label("Only runs on deploy branches")
                    .checked(deploys_only)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.change(cx, |settings| settings.deploys_only = *checked);
                    })),
            )
            .when(deploys_only, |this| {
                this.child(Input::new(&self.branches).small())
            })
    }

    fn size(&self, cx: &mut Context<Self>) -> Div {
        let current = self.store.read(cx).settings().scale;
        let scales = [
            ("Small", Scale::Small),
            ("Medium", Scale::Medium),
            ("Large", Scale::Large),
        ];
        section("Size", cx).child(h_flex().gap_1().children(scales.map(|(label, scale)| {
            choice(label.into(), label.into(), current == scale, cx, {
                move |settings| settings.scale = scale
            })
        })))
    }

    fn app(&self, cx: &mut Context<Self>) -> Div {
        section("App", cx)
            .child(
                Switch::new("login")
                    .small()
                    .label("Start at login")
                    .checked(self.starts_at_login)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        let result = login::set(*checked);
                        this.starts_at_login = login::enabled();
                        this.store.update(cx, |store, cx| store.report(result, cx));
                    })),
            )
            .child(
                h_flex().child(
                    Button::new("edit-file")
                        .outline()
                        .small()
                        .label("Edit settings.json")
                        .tooltip("Changes apply as soon as you save the file")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, Store::edit_file);
                        })),
                ),
            )
    }

    fn refresh(&self, cx: &mut Context<Self>) -> Div {
        let settings = self.store.read(cx).settings();
        let (active, idle) = (settings.active_secs, settings.idle_secs);
        section("Refresh", cx)
            .child(hint("While something runs", cx))
            .child(intervals([5, 10, 20, 30], active, cx, |settings| {
                &mut settings.active_secs
            }))
            .child(hint("Otherwise", cx))
            .child(intervals([15, 30, 60, 120], idle, cx, |settings| {
                &mut settings.idle_secs
            }))
    }
}

fn intervals<const N: usize>(
    choices: [u64; N],
    current: u64,
    cx: &mut Context<Preferences>,
    field: fn(&mut Settings) -> &mut u64,
) -> Div {
    h_flex().gap_1().children(choices.map(|seconds| {
        let id = SharedString::from(format!("interval-{}-{seconds}", choices[0]));
        choice(id, format!("{seconds}s").into(), seconds == current, cx, {
            move |settings| *field(settings) = seconds
        })
    }))
}

/// One button of a group where the current value is highlighted.
fn choice(
    id: SharedString,
    label: SharedString,
    selected: bool,
    cx: &mut Context<Preferences>,
    apply: impl Fn(&mut Settings) + 'static,
) -> Button {
    Button::new(id)
        .outline()
        .small()
        .label(label)
        .selected(selected)
        .on_click(cx.listener(move |this, _, _, cx| this.change(cx, &apply)))
}

fn section(title: &'static str, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .pb_4()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().font_semibold().child(title))
}

fn hint(text: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .p_4()
            .gap_4()
            .child(self.size(cx))
            .child(self.features(cx))
            .child(self.app(cx))
            .child(self.repositories(cx))
            .child(self.filter(cx))
            .child(self.refresh(cx))
            .child(self.account(cx))
    }
}
