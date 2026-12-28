use std::time::Duration;

use chrono::{Local, TimeDelta, Utc};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, Theme,
    button::{Button, ButtonVariants as _},
    h_flex,
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, assets::IconName,
    div, prelude::FluentBuilder as _, px, relative, size,
};

use crate::{
    format,
    github::{Run, RunState, expected_duration},
    preferences::Preferences,
    settings::{Scale, View},
    store::Store,
};

const HISTORY: usize = 20;
const RECENT_RUNS: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Runs,
    Settings,
}

pub struct Panel {
    store: Entity<Store>,
    page: Page,
    scale: Scale,
    preferences: Entity<Preferences>,
    _subscriptions: Vec<Subscription>,
    _clock: Task<()>,
}

impl Panel {
    pub fn new(
        store: Entity<Store>,
        page: Page,
        on_close: impl Fn(&mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scale = store.read(cx).settings().scale;
        apply_look(scale, window, cx);
        let preferences = cx.new(|cx| Preferences::new(store.clone(), window, cx));
        let subscriptions = vec![
            cx.observe_in(&store, window, |this, store, window, cx| {
                let scale = store.read(cx).settings().scale;
                if this.scale != scale {
                    this.scale = scale;
                    apply_look(scale, window, cx);
                    let height = panel_size(scale).height.min(window_limit(window, cx));
                    window.resize(size(panel_size(scale).width, height));
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, move |_, window, cx| {
                // The driver keeps the app inactive.
                if !window.is_window_active() && !cfg!(feature = "driver") {
                    window.remove_window();
                    on_close(cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                apply_look(this.scale, window, cx);
            }),
        ];
        // Elapsed times advance between polls.
        let clock = cx.spawn(async move |this, cx| {
            while this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        });
        Self {
            store,
            page,
            scale,
            preferences,
            _subscriptions: subscriptions,
            _clock: clock,
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let view = store.settings().view;
        let active = store.active_count();
        let failed = store
            .settings()
            .repos
            .iter()
            .filter(|repo| store.repo_state(repo) == Some(RunState::Failure))
            .count();
        let summary = match (active, failed) {
            (0, 0) => "All quiet".to_string(),
            (0, failed) => format!("{failed} failing"),
            (active, 0) => format!("{active} in progress"),
            (active, failed) => format!("{active} in progress, {failed} failing"),
        };
        let repos = &store.settings().repos;
        let refreshing = !repos.is_empty()
            && repos
                .iter()
                .all(|repo| store.repo(repo).is_some_and(|state| state.requested));
        let on_runs = self.page == Page::Runs;
        let views = [
            (View::Cards, "Cards", IconName::LayoutGrid),
            (View::List, "List", IconName::List),
            (View::Runs, "All runs", IconName::Activity),
        ];
        h_flex()
            .px_4()
            .py_3()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .child(div().font_semibold().child("Onyx"))
                    .child(muted(summary, cx)),
            )
            .children(views.map(|(target, label, icon)| {
                Button::new(label)
                    .ghost()
                    .small()
                    .icon(icon)
                    .tooltip(label)
                    .accessibility_label(label)
                    .selected(on_runs && view == target)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.page = Page::Runs;
                        this.store.update(cx, |store, cx| {
                            store.change(cx, |settings| settings.view = target);
                        });
                        cx.notify();
                    }))
            }))
            .child(
                Button::new("refresh")
                    .ghost()
                    .small()
                    .icon(IconName::RefreshCw)
                    .loading(refreshing)
                    .tooltip("Fetch every repository now")
                    .accessibility_label("Refresh")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, Store::refresh);
                    })),
            )
            .child(
                Button::new("settings")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .tooltip("Settings")
                    .accessibility_label("Settings")
                    .selected(!on_runs)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = match this.page {
                            Page::Runs => Page::Settings,
                            Page::Settings => Page::Runs,
                        };
                        cx.notify();
                    })),
            )
    }

    fn error_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let store = self.store.read(cx);
        let problems = store.problems();
        let dismissible = store.error.is_some();
        if problems.is_empty() {
            return None;
        }
        // `danger_foreground` is unreadable on `danger` in the dark theme.
        let color = cx.theme().background;
        Some(
            h_flex()
                .px_4()
                .py_2()
                .gap_2()
                .items_start()
                .bg(cx.theme().danger)
                .text_color(color)
                .text_xs()
                .font_medium()
                .child(Icon::new(IconName::TriangleAlert).small().text_color(color))
                .child(v_flex().flex_1().min_w_0().gap_1().children(problems))
                .when(dismissible, |this| {
                    this.child(
                        Button::new("dismiss")
                            .danger()
                            .xsmall()
                            .icon(IconName::X)
                            .accessibility_label("Dismiss")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| store.report(Ok(()), cx));
                            })),
                    )
                }),
        )
    }

    fn footer(&self, cx: &App) -> Div {
        let store = self.store.read(cx);
        let updated = store
            .updated_at
            .map(|at| format!("Updated {}", at.format("%H:%M:%S")))
            .unwrap_or_default();
        let quota = store
            .quota()
            .filter(|_| store.settings().features.quota)
            .map(|quota| {
                let reset = quota.reset.with_timezone(&Local).format("%H:%M");
                format!("API {}/{}, resets {reset}", quota.remaining, quota.limit)
            });
        h_flex()
            .px_4()
            .py_2()
            .justify_between()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(muted(updated, cx))
            .children(quota.map(|quota| muted(quota, cx)))
    }

    fn body(&self, cx: &App) -> Div {
        let store = self.store.read(cx);
        let repos = &store.settings().repos;
        if repos.is_empty() {
            return div()
                .p_8()
                .text_center()
                .child(muted("Add a repository in Settings to start.", cx));
        }
        match store.settings().view {
            View::Cards => v_flex()
                .p_3()
                .gap_3()
                .children(repos.iter().map(|repo| card(&self.store, repo, cx))),
            View::List => v_flex()
                .p_2()
                .children(repos.iter().map(|repo| list_row(&self.store, repo, cx))),
            View::Runs => {
                let runs = store.all_runs();
                v_flex()
                    .p_2()
                    .when(runs.is_empty(), |this| {
                        this.child(muted("No runs to show.", cx).p_4())
                    })
                    .children(
                        runs.into_iter()
                            .take(RECENT_RUNS)
                            .map(|(repo, run)| run_row(store, repo, run, true, cx)),
                    )
            }
        }
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.header(cx))
            .children(self.error_bar(cx))
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .id("body")
                        .size_full()
                        .child(match self.page {
                            Page::Runs => self.body(cx).into_any_element(),
                            Page::Settings => self.preferences.clone().into_any_element(),
                        })
                        .overflow_y_scrollbar(),
                ),
            )
            .child(self.footer(cx))
    }
}

pub fn panel_size(scale: Scale) -> Size<Pixels> {
    let unit = scale.font_size();
    size(px(29.0 * unit), px(42.0 * unit))
}

fn window_limit(window: &Window, cx: &App) -> Pixels {
    window.display(cx).map_or(px(f32::MAX), |display| {
        display.visible_bounds().size.height - px(16.0)
    })
}

/// Loading the system theme resets its font size.
fn apply_look(scale: Scale, window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
    Theme::global_mut(cx).font_size = px(scale.font_size());
    window.refresh();
}

fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn state_color(state: Option<RunState>, cx: &App) -> Hsla {
    match state {
        Some(RunState::Running) => cx.theme().info,
        Some(RunState::Queued) => cx.theme().warning,
        Some(RunState::Failure) => cx.theme().danger,
        Some(RunState::Success) => cx.theme().success,
        Some(RunState::Neutral) | None => cx.theme().muted_foreground,
    }
}

fn state_icon(state: Option<RunState>, cx: &App) -> AnyElement {
    let color = state_color(state, cx);
    let icon = match state {
        Some(RunState::Running) => {
            return Spinner::new().small().color(color).into_any_element();
        }
        Some(RunState::Queued) => IconName::Clock,
        Some(RunState::Failure) => IconName::CircleX,
        Some(RunState::Success) => IconName::CircleCheck,
        Some(RunState::Neutral) => IconName::CircleSlash,
        None => IconName::Circle,
    };
    Icon::new(icon).small().text_color(color).into_any_element()
}

fn link(id: String, icon: IconName, label: String, hint: &'static str, url: String) -> Button {
    Button::new(SharedString::from(id))
        .ghost()
        .xsmall()
        .icon(icon)
        .label(label)
        .tooltip(hint)
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn repo_links(store: &Store, repo: &str) -> Vec<Button> {
    let features = store.settings().features;
    let Some(overview) = store.overviews.get(repo) else {
        return Vec::new();
    };
    let base = format!("https://github.com/{repo}");
    let mut links = Vec::new();
    if features.pulls {
        links.push(link(
            format!("{repo}-pulls"),
            IconName::GitPullRequest,
            overview.pulls.to_string(),
            "Open pull requests",
            format!("{base}/pulls"),
        ));
    }
    if features.issues {
        links.push(link(
            format!("{repo}-issues"),
            IconName::CircleDot,
            overview.issues.to_string(),
            "Open issues",
            format!("{base}/issues"),
        ));
    }
    if let Some(release) = overview.release.as_ref().filter(|_| features.releases) {
        links.push(link(
            format!("{repo}-release"),
            IconName::Tag,
            release.tag.clone(),
            "Latest release",
            release.url.clone(),
        ));
    }
    links
}

fn repo_title(entity: &Entity<Store>, repo: &str, cx: &App) -> Div {
    let store = entity.read(cx);
    let url = format!("https://github.com/{repo}/actions");
    let hover = cx.theme().link_hover;
    h_flex()
        .gap_2()
        .child(state_icon(store.repo_state(repo), cx))
        .child(
            div()
                .id(SharedString::from(format!("{repo}-title")))
                .flex_1()
                .min_w_0()
                .truncate()
                .font_medium()
                .cursor_pointer()
                .hover(move |style| style.text_color(hover))
                .on_click(move |_, _, cx| cx.open_url(&url))
                .child(format::repo_name(repo).to_string()),
        )
        .children(repo_links(store, repo))
        .child(fetch_button(entity, repo, cx))
}

fn fetch_button(entity: &Entity<Store>, repo: &str, cx: &App) -> Button {
    let requested = entity
        .read(cx)
        .repo(repo)
        .is_some_and(|state| state.requested);
    let (store, target) = (entity.clone(), repo.to_string());
    Button::new(SharedString::from(format!("{repo}-fetch")))
        .ghost()
        .xsmall()
        .icon(IconName::RefreshCw)
        .loading(requested)
        .tooltip("Fetch now")
        .accessibility_label(format!("Fetch {}", format::repo_name(repo)))
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| store.refresh_repo(&target, cx));
        })
}

fn local_line(store: &Store, repo: &str) -> Option<Div> {
    let local = store
        .locals
        .get(repo)
        .filter(|_| store.settings().features.local)?;
    let mut text = local.branch.clone();
    for (count, label) in [
        (local.ahead as usize, "ahead"),
        (local.behind as usize, "behind"),
        (local.changes, "changed"),
    ] {
        if count > 0 {
            text.push_str(&format!(", {count} {label}"));
        }
    }
    let path = local.path.clone();
    Some(
        h_flex().child(
            Button::new(SharedString::from(format!("{repo}-local")))
                .ghost()
                .xsmall()
                .icon(IconName::GitBranch)
                .label(text)
                .tooltip("Show the local checkout in Finder")
                .on_click(move |_, _, cx| cx.reveal_path(path.as_ref())),
        ),
    )
}

fn problem(store: &Store, repo: &str, cx: &App) -> Option<Div> {
    let error = store.repo(repo)?.error.clone()?;
    Some(div().text_xs().text_color(cx.theme().danger).child(error))
}

fn card(entity: &Entity<Store>, repo: &str, cx: &App) -> Div {
    let store = entity.read(cx);
    let features = store.settings().features;
    let runs: Vec<&Run> = store.runs(repo).collect();
    let mut shown: Vec<&Run> = runs.iter().copied().filter(|run| run.is_active()).collect();
    if shown.is_empty() {
        shown.extend(runs.first());
    }
    let loading = features.runs
        && store
            .repo(repo)
            .is_none_or(|state| !state.loaded && state.error.is_none());
    v_flex()
        .p_3()
        .gap_2()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().group_box)
        .child(repo_title(entity, repo, cx))
        .children(local_line(store, repo))
        .children(problem(store, repo, cx))
        .when(loading, |this| this.child(muted("Loading…", cx)))
        .children(
            shown
                .into_iter()
                .map(|run| run_row(store, repo, run, false, cx)),
        )
        .children(features.history.then(|| history(&runs, cx)).flatten())
}

fn list_row(entity: &Entity<Store>, repo: &str, cx: &App) -> Div {
    let store = entity.read(cx);
    let latest = store
        .runs(repo)
        .find(|run| run.is_active())
        .or_else(|| store.runs(repo).next());
    let detail = latest.map(|run| {
        let when = if run.is_active() {
            format::duration(run.elapsed(Utc::now()))
        } else {
            format::age(Utc::now() - run.updated_at)
        };
        format!("{} · {} · {when}", run.workflow(), run.branch())
    });
    v_flex()
        .px_2()
        .py_1p5()
        .child(repo_title(entity, repo, cx))
        .child(
            v_flex()
                .pl_6()
                .children(detail.map(|detail| muted(detail, cx).truncate()))
                .children(problem(store, repo, cx)),
        )
}

fn run_row(store: &Store, repo: &str, run: &Run, with_repo: bool, cx: &App) -> AnyElement {
    let now = Utc::now();
    let elapsed = run.elapsed(now);
    let running = run.state() == RunState::Running;
    let state = store.repo(repo);
    let job = state.and_then(|state| state.data.jobs.get(&run.id));
    let expected = state
        .filter(|_| running)
        .and_then(|state| expected_duration(&state.data.runs, run));
    let mut timing = format::duration(elapsed);
    if let Some(expected) = expected {
        timing.push_str(&format!(" / ~{}", format::duration(expected)));
    }
    let detail = match job.and_then(|job| Some((job, job.current.as_ref()?))) {
        Some((job, current)) => format!("{current} ({}/{} jobs)", job.done, job.total),
        None if run.is_active() => run.status.replace('_', " "),
        None => {
            let author = run.actor.as_ref().map_or("-", |actor| &actor.login);
            let age = format::age(now - run.updated_at);
            format!("{age} · {author} · {}", run.display_title)
        }
    };
    let title = if with_repo {
        format!("{} · {}", format::repo_name(repo), run.workflow())
    } else {
        run.workflow().to_string()
    };
    let url = run.html_url.clone();
    let hover = cx.theme().list_hover;
    v_flex()
        .id(SharedString::from(format!("run-{}", run.id)))
        .px_2()
        .py_1p5()
        .gap_1()
        .rounded(cx.theme().radius)
        .hover(move |style| style.bg(hover))
        .cursor_pointer()
        .on_click(move |_, _, cx| cx.open_url(&url))
        .child(
            h_flex()
                .gap_2()
                .when(with_repo || run.is_active(), |this| {
                    this.child(state_icon(Some(run.state()), cx))
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(relative(0.55))
                        .truncate()
                        .child(title),
                )
                .child(
                    muted(run.branch().to_string(), cx)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(muted(timing, cx).flex_shrink_0()),
        )
        .child(muted(detail, cx).truncate())
        .children(expected.map(|expected| {
            Progress::new(SharedString::from(format!("progress-{}", run.id)))
                .xsmall()
                .color(cx.theme().info)
                .value(progress(elapsed, expected))
        }))
        .into_any_element()
}

/// An estimate never reaches the end while the run is still going.
fn progress(elapsed: TimeDelta, expected: TimeDelta) -> f32 {
    let ratio = elapsed.num_seconds() as f32 / expected.num_seconds().max(1) as f32;
    (ratio * 100.0).min(95.0)
}

/// Durations of the latest finished runs, oldest first, with their success rate.
fn history(runs: &[&Run], cx: &App) -> Option<Div> {
    let finished: Vec<_> = runs
        .iter()
        .filter(|run| !run.is_active())
        .take(HISTORY)
        .map(|run| {
            let seconds = run.elapsed(run.updated_at).num_seconds();
            (run.state(), seconds as f32)
        })
        .collect();
    if finished.len() < 2 {
        return None;
    }
    let longest = finished
        .iter()
        .map(|(_, seconds)| *seconds)
        .fold(1.0, f32::max);
    let count = |wanted| {
        finished
            .iter()
            .filter(|(state, _)| *state == wanted)
            .count()
    };
    let (passed, failed) = (count(RunState::Success), count(RunState::Failure));
    let total: f32 = finished.iter().map(|(_, seconds)| seconds).sum();
    let average = TimeDelta::seconds((total / finished.len() as f32) as i64);
    let mut summary = format!("avg {}", format::duration(average));
    if let Some(rate) = (passed * 100).checked_div(passed + failed) {
        summary.push_str(&format!(" · {rate}% passed"));
    }
    let bars = finished.iter().rev().map(|(state, seconds)| {
        div()
            .w(px(5.0))
            .h(px((seconds / longest * 20.0).max(3.0)))
            .rounded(px(1.0))
            .bg(state_color(Some(*state), cx))
    });
    Some(
        h_flex()
            .px_2()
            .gap_3()
            .items_end()
            .child(h_flex().h(px(20.0)).items_end().gap(px(2.0)).children(bars))
            .child(muted(summary, cx)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_stops_before_the_end() {
        assert_eq!(progress(TimeDelta::minutes(2), TimeDelta::minutes(4)), 50.0);
        assert_eq!(progress(TimeDelta::minutes(9), TimeDelta::minutes(4)), 95.0);
        assert_eq!(progress(TimeDelta::zero(), TimeDelta::zero()), 0.0);
    }
}
