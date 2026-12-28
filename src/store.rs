use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::Result;
use chrono::{DateTime, Local, Utc};
use gpui_kit::{App, AppContext as _, Context, SystemNotification, Task};

use crate::{
    format,
    github::{self, Client, Overview, Quota, RepoRuns, Run, RunState},
    local::{self, LocalStatus},
    settings::{self, Auth, Settings},
};

const TICK: Duration = Duration::from_secs(1);
const OVERVIEW_INTERVAL: Duration = Duration::from_secs(120);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(30);
const LOW_QUOTA_INTERVAL: Duration = Duration::from_secs(120);

pub struct RepoState {
    pub data: RepoRuns,
    pub loaded: bool,
    pub error: Option<String>,
    due: Instant,
    fetching: bool,
    /// Asked by the user and not answered yet.
    pub requested: bool,
}

impl Default for RepoState {
    fn default() -> Self {
        Self {
            data: RepoRuns::default(),
            loaded: false,
            error: None,
            due: Instant::now(),
            fetching: false,
            requested: false,
        }
    }
}

pub struct Store {
    settings: Settings,
    /// Version of the settings file already applied.
    file_version: Option<SystemTime>,
    file_error: Option<String>,
    overview_error: Option<String>,
    client: Option<Arc<Client>>,
    connecting: bool,
    connect_due: Instant,
    overview_due: Instant,
    repos: HashMap<String, RepoState>,
    pub overviews: HashMap<String, Overview>,
    pub locals: HashMap<String, LocalStatus>,
    pub gh_accounts: Vec<String>,
    pub error: Option<String>,
    pub updated_at: Option<DateTime<Local>>,
    _polling: Task<()>,
}

impl Store {
    pub fn new(settings: Settings, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            let accounts = cx.background_spawn(async { github::gh_accounts() }).await;
            this.update(cx, |this, cx| {
                this.gh_accounts = accounts;
                cx.notify();
            })
            .ok();
        })
        .detach();
        let polling = cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.tick(cx)).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        });
        Self {
            settings,
            file_version: None,
            file_error: None,
            overview_error: None,
            client: None,
            connecting: false,
            connect_due: Instant::now(),
            overview_due: Instant::now(),
            repos: HashMap::new(),
            overviews: HashMap::new(),
            locals: HashMap::new(),
            gh_accounts: Vec::new(),
            error: None,
            updated_at: None,
            _polling: polling,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Applies and saves a change made in the app.
    pub fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        self.reload_file(cx);
        // Saving now would destroy the edits that need a fix.
        if self.file_error.is_some() {
            return;
        }
        let mut settings = self.settings.clone();
        edit(&mut settings);
        if settings == self.settings {
            return;
        }
        if let Err(error) = settings.save() {
            self.error = Some(format!("settings not saved: {error:#}"));
        }
        self.file_version = settings::modified();
        self.apply(settings, cx);
    }

    /// Opens the settings file, with every option in it.
    pub fn edit_file(&mut self, cx: &mut Context<Self>) {
        self.reload_file(cx);
        let saved = if self.file_error.is_some() {
            Ok(())
        } else {
            self.settings.save()
        };
        self.file_version = settings::modified();
        self.report(saved.and_then(|()| settings::edit_file()), cx);
    }

    /// Picks up edits made to the settings file. An invalid file leaves the current settings.
    fn reload_file(&mut self, cx: &mut Context<Self>) {
        let version = settings::modified();
        if version.is_none() || version == self.file_version {
            return;
        }
        self.file_version = version;
        match Settings::load() {
            Ok(settings) => {
                self.file_error = None;
                self.apply(settings, cx);
            }
            Err(error) => self.file_error = Some(format!("settings.json: {error:#}")),
        }
        cx.notify();
    }

    fn apply(&mut self, settings: Settings, cx: &mut Context<Self>) {
        if settings == self.settings {
            return;
        }
        let before = std::mem::replace(&mut self.settings, settings);
        self.repos
            .retain(|repo, _| self.settings.repos.contains(repo));
        if self.settings.auth != before.auth {
            self.reconnect(cx);
        } else if self.settings.view == before.view {
            self.refresh(cx);
        }
        cx.notify();
    }

    pub fn save_token(&mut self, token: &str, cx: &mut Context<Self>) {
        match settings::save_token(token) {
            Ok(()) if self.settings.auth == Auth::Token => self.reconnect(cx),
            Ok(()) => self.change(cx, |settings| settings.auth = Auth::Token),
            Err(error) => self.error = Some(format!("token not saved: {error:#}")),
        }
        cx.notify();
    }

    pub fn repo(&self, repo: &str) -> Option<&RepoState> {
        self.repos.get(repo)
    }

    /// Everything wrong right now. Repositories with the same problem share a line.
    pub fn problems(&self) -> Vec<String> {
        let general = [&self.file_error, &self.error, &self.overview_error];
        let mut problems: Vec<String> = general.into_iter().flatten().cloned().collect();
        let mut by_error: Vec<(&str, Vec<&str>)> = Vec::new();
        for repo in &self.settings.repos {
            let Some(error) = self.repo(repo).and_then(|state| state.error.as_deref()) else {
                continue;
            };
            let name = format::repo_name(repo);
            match by_error.iter_mut().find(|(known, _)| *known == error) {
                Some((_, names)) => names.push(name),
                None => by_error.push((error, vec![name])),
            }
        }
        problems.extend(
            by_error
                .into_iter()
                .map(|(error, names)| format!("{}: {error}", names.join(", "))),
        );
        problems
    }

    /// Shows the failure of an action until the next one or until it is dismissed.
    pub fn report(&mut self, result: Result<()>, cx: &mut Context<Self>) {
        self.error = result.err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    pub fn quota(&self) -> Option<Quota> {
        self.client.as_ref()?.quota()
    }

    pub fn runs(&self, repo: &str) -> impl Iterator<Item = &Run> {
        self.repos
            .get(repo)
            .into_iter()
            .flat_map(|state| &state.data.runs)
            .filter(|run| self.is_shown(run))
    }

    fn is_shown(&self, run: &Run) -> bool {
        self.settings.features.runs
            && (!self.settings.deploys_only || run.is_deploy(&self.settings.deploy_branches))
    }

    /// Runs of every repository: active first, then the most recent.
    pub fn all_runs(&self) -> Vec<(&str, &Run)> {
        let mut runs: Vec<_> = self
            .settings
            .repos
            .iter()
            .flat_map(|repo| self.runs(repo).map(move |run| (repo.as_str(), run)))
            .collect();
        runs.sort_by_key(|(_, run)| (!run.is_active(), -run.run_started_at.timestamp()));
        runs
    }

    pub fn active_count(&self) -> usize {
        self.settings
            .repos
            .iter()
            .flat_map(|repo| self.runs(repo))
            .filter(|run| run.is_active())
            .count()
    }

    pub fn repo_state(&self, repo: &str) -> Option<RunState> {
        overall_state(self.runs(repo))
    }

    /// Most relevant state across repositories, for the menu bar.
    pub fn overall(&self) -> Option<RunState> {
        self.settings
            .repos
            .iter()
            .filter_map(|repo| self.repo_state(repo))
            .min()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        for state in self.repos.values_mut() {
            state.due = now;
            state.requested = true;
        }
        self.overview_due = now;
        self.connect_due = now;
        self.tick(cx);
        cx.notify();
    }

    pub fn refresh_repo(&mut self, repo: &str, cx: &mut Context<Self>) {
        if let Some(state) = self.repos.get_mut(repo) {
            state.due = Instant::now();
            state.requested = true;
        }
        self.overview_due = Instant::now();
        self.tick(cx);
        cx.notify();
    }

    fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.client = None;
        self.connect(cx);
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        self.connecting = true;
        self.connect_due = Instant::now() + RECONNECT_INTERVAL;
        let auth = self.settings.auth.clone();
        cx.spawn(async move |this, cx| {
            let requested = auth.clone();
            let client = cx
                .background_spawn(async move { Client::new(&requested) })
                .await;
            this.update(cx, |this, cx| {
                if this.settings.auth != auth {
                    return;
                }
                this.connecting = false;
                match client {
                    Ok(client) => {
                        this.client = Some(Arc::new(client));
                        this.error = None;
                        this.refresh(cx);
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.reload_file(cx);
        let now = Instant::now();
        let Some(client) = self.client.clone() else {
            if !self.connecting && self.connect_due <= now {
                self.connect(cx);
            }
            return;
        };
        if self.overview_due <= now {
            self.overview_due = now + OVERVIEW_INTERVAL;
            self.fetch_overviews(&client, cx);
            self.fetch_locals(cx);
        }
        if !self.settings.features.runs {
            return;
        }
        for repo in self.settings.repos.clone() {
            let state = self.repos.entry(repo.clone()).or_default();
            if !state.fetching && state.due <= now {
                state.fetching = true;
                self.fetch_runs(&client, repo, cx);
            }
        }
    }

    fn fetch_runs(&self, client: &Arc<Client>, repo: String, cx: &mut Context<Self>) {
        let with_jobs = self.settings.features.job_progress;
        let request = cx.background_spawn({
            let (client, repo) = (client.clone(), repo.clone());
            async move { client.repo_runs(&repo, with_jobs) }
        });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            this.update(cx, |this, cx| this.apply_runs(&repo, result, cx))
                .ok();
        })
        .detach();
    }

    fn apply_runs(&mut self, repo: &str, result: Result<RepoRuns>, cx: &mut Context<Self>) {
        let quota = self.quota();
        let Some(state) = self.repos.get_mut(repo) else {
            return;
        };
        state.fetching = false;
        state.requested = false;
        let mut finished = Vec::new();
        match result {
            Ok(data) => {
                finished = newly_finished(&state.data.runs, &data.runs);
                state.data = data;
                state.loaded = true;
                state.error = None;
                self.updated_at = Some(Local::now());
            }
            Err(error) => state.error = Some(format!("{error:#}")),
        }
        let active = state.data.runs.iter().any(Run::is_active);
        state.due = Instant::now() + poll_interval(active, quota, &self.settings);
        if self.settings.features.notifications {
            for run in finished.iter().filter(|run| self.is_shown(run)) {
                notify_finished(repo, run, cx);
            }
        }
        cx.notify();
    }

    fn fetch_overviews(&self, client: &Arc<Client>, cx: &mut Context<Self>) {
        let features = self.settings.features;
        let repos = self.settings.repos.clone();
        if repos.is_empty() || !(features.pulls || features.issues || features.releases) {
            return;
        }
        let client = client.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { client.overviews(&repos) })
                .await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(overviews) => {
                        this.overviews = overviews;
                        this.overview_error = None;
                    }
                    Err(error) => {
                        this.overview_error = Some(format!("pull requests and issues: {error:#}"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fetch_locals(&self, cx: &mut Context<Self>) {
        let (root, repos) = (
            self.settings.local_root.clone(),
            self.settings.repos.clone(),
        );
        if !self.settings.features.local || root.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let locals = cx
                .background_spawn(async move {
                    repos
                        .into_iter()
                        .filter_map(|repo| Some((repo.clone(), local::status(&root, &repo)?)))
                        .collect()
                })
                .await;
            this.update(cx, |this, cx| {
                this.locals = locals;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn overall_state<'a>(runs: impl Iterator<Item = &'a Run>) -> Option<RunState> {
    let mut latest = None;
    for run in runs {
        if run.is_active() {
            return Some(RunState::Running);
        }
        latest = latest.or(Some(run.state()));
    }
    latest
}

fn poll_interval(active: bool, quota: Option<Quota>, settings: &Settings) -> Duration {
    let interval = if active {
        settings.active_interval()
    } else {
        settings.idle_interval()
    };
    let low =
        quota.is_some_and(|quota| quota.reset > Utc::now() && quota.remaining * 10 < quota.limit);
    if low {
        interval.max(LOW_QUOTA_INTERVAL)
    } else {
        interval
    }
}

/// Runs that ended since the previous poll, including those that started after it.
fn newly_finished(before: &[Run], after: &[Run]) -> Vec<Run> {
    let Some(newest) = before.iter().map(|run| run.id).max() else {
        return Vec::new();
    };
    after
        .iter()
        .filter(|run| !run.is_active())
        .filter(|run| {
            run.id > newest || before.iter().any(|old| old.id == run.id && old.is_active())
        })
        .cloned()
        .collect()
}

fn notify_finished(repo: &str, run: &Run, cx: &App) {
    let outcome = match run.state() {
        RunState::Success => "✅",
        RunState::Failure => "❌",
        _ => "⚪",
    };
    let duration = format::duration(run.elapsed(Utc::now()));
    cx.show_system_notification(SystemNotification {
        // The click handler opens the tag.
        tag: run.html_url.clone().into(),
        title: format!("{outcome} {} · {}", format::repo_name(repo), run.branch()).into(),
        body: format!("{} in {duration}: {}", run.workflow(), run.display_title).into(),
        actions: Vec::new(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::tests::run;
    use chrono::TimeDelta;

    #[test]
    fn newly_finished_reports_ended_and_missed_runs_once() {
        let before = [
            run(1, "completed", Some("success"), 1),
            run(2, "in_progress", None, 0),
        ];
        let after = [
            run(4, "queued", None, 0),
            run(3, "completed", Some("failure"), 1),
            run(2, "completed", Some("success"), 1),
            run(1, "completed", Some("success"), 1),
        ];
        let ids = |runs: Vec<Run>| runs.iter().map(|run| run.id).collect::<Vec<_>>();
        assert_eq!(ids(newly_finished(&before, &after)), [3, 2]);
        assert!(newly_finished(&after, &after).is_empty());
        assert!(
            newly_finished(&[], &after).is_empty(),
            "first load is silent"
        );
    }

    #[test]
    fn repo_state_prefers_active_runs_then_the_latest() {
        let failed = run(2, "completed", Some("failure"), 1);
        let passed = run(1, "completed", Some("success"), 1);
        let active = run(0, "queued", None, 0);
        let state = |runs: &[&Run]| overall_state(runs.iter().copied());
        assert_eq!(state(&[&failed, &passed]), Some(RunState::Failure));
        assert_eq!(state(&[&passed, &active]), Some(RunState::Running));
        assert_eq!(state(&[]), None);
    }

    #[test]
    fn polling_slows_down_when_the_quota_runs_low() {
        let settings = Settings::default();
        let quota = |remaining| {
            Some(Quota {
                limit: 5000,
                remaining,
                reset: Utc::now() + TimeDelta::minutes(10),
            })
        };
        assert_eq!(poll_interval(true, quota(4000), &settings).as_secs(), 10);
        assert_eq!(poll_interval(false, quota(4000), &settings).as_secs(), 30);
        assert_eq!(
            poll_interval(true, quota(400), &settings),
            LOW_QUOTA_INTERVAL
        );
    }
}
