use std::{
    collections::HashMap,
    path::Path,
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use chrono::{DateTime, Local, TimeDelta, Utc};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::settings::{self, Auth};

/// Builds with the driver can talk to the fake GitHub of `script/demo`.
fn api() -> String {
    std::env::var("ONYX_API")
        .ok()
        .filter(|_| cfg!(feature = "driver"))
        .unwrap_or_else(|| "https://api.github.com".into())
}

/// Ordered by how much it deserves attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunState {
    Running,
    Queued,
    Failure,
    Success,
    Neutral,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Actor {
    pub login: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Run {
    pub id: u64,
    pub name: Option<String>,
    pub display_title: String,
    pub head_branch: Option<String>,
    pub event: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub workflow_id: u64,
    pub html_url: String,
    pub run_started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub actor: Option<Actor>,
}

impl Run {
    pub fn state(&self) -> RunState {
        match (self.status.as_str(), self.conclusion.as_deref()) {
            ("completed", Some("success")) => RunState::Success,
            ("completed", Some("failure" | "timed_out" | "startup_failure")) => RunState::Failure,
            ("completed", _) => RunState::Neutral,
            ("in_progress", _) => RunState::Running,
            _ => RunState::Queued,
        }
    }

    pub fn is_active(&self) -> bool {
        self.status != "completed"
    }

    /// Workflows without a `name` are reported by GitHub with their file path.
    pub fn workflow(&self) -> &str {
        let name = self.name.as_deref().unwrap_or("Workflow");
        if name.starts_with(".github/") {
            name.rsplit('/').next().unwrap_or(name)
        } else {
            name
        }
    }

    pub fn branch(&self) -> &str {
        self.head_branch.as_deref().unwrap_or("-")
    }

    pub fn elapsed(&self, now: DateTime<Utc>) -> TimeDelta {
        let end = if self.is_active() {
            now
        } else {
            self.updated_at
        };
        (end - self.run_started_at).max(TimeDelta::zero())
    }

    pub fn is_deploy(&self, branches: &[String]) -> bool {
        !self.event.starts_with("pull_request")
            && branches.iter().any(|branch| branch == self.branch())
    }
}

/// Median duration of the successful runs of the same workflow, preferring the same branch.
pub fn expected_duration(runs: &[Run], run: &Run) -> Option<TimeDelta> {
    let durations = |same_branch: bool| {
        let mut durations: Vec<_> = runs
            .iter()
            .filter(|other| {
                other.workflow_id == run.workflow_id
                    && other.state() == RunState::Success
                    && (!same_branch || other.head_branch == run.head_branch)
            })
            .map(|other| other.elapsed(other.updated_at))
            .collect();
        durations.sort();
        durations.get(durations.len() / 2).copied()
    };
    durations(true).or_else(|| durations(false))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobProgress {
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
}

#[derive(Deserialize)]
struct RunsPage {
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct JobsPage {
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
struct Job {
    name: String,
    status: String,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    name: String,
    status: String,
}

fn job_progress(jobs: &[Job]) -> JobProgress {
    let current = jobs
        .iter()
        .find(|job| job.status == "in_progress")
        .map(
            |job| match job.steps.iter().find(|step| step.status == "in_progress") {
                Some(step) => format!("{} › {}", job.name, step.name),
                None => job.name.clone(),
            },
        );
    JobProgress {
        done: jobs.iter().filter(|job| job.status == "completed").count(),
        total: jobs.len(),
        current,
    }
}

#[derive(Clone, Debug, Default)]
pub struct RepoRuns {
    pub runs: Vec<Run>,
    pub jobs: HashMap<u64, JobProgress>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    pub pulls: u64,
    pub issues: u64,
    pub release: Option<Release>,
}

#[derive(Clone, Copy, Debug)]
pub struct Quota {
    pub limit: u64,
    pub remaining: u64,
    pub reset: DateTime<Utc>,
}

struct Cached {
    etag: String,
    body: String,
}

pub struct Client {
    agent: ureq::Agent,
    api: String,
    token: String,
    cache: Mutex<HashMap<String, Cached>>,
    quota: Mutex<Option<Quota>>,
    blocked_until: Mutex<Option<DateTime<Utc>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Client {
    pub fn new(auth: &Auth) -> Result<Self> {
        let token = match auth {
            Auth::Gh(user) => gh_token(user.as_deref())?,
            Auth::Token => settings::load_token()?,
        };
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .user_agent("onyx")
            .build()
            .into();
        Ok(Self {
            agent,
            api: api(),
            token,
            cache: Mutex::default(),
            quota: Mutex::default(),
            blocked_until: Mutex::default(),
        })
    }

    pub fn quota(&self) -> Option<Quota> {
        *lock(&self.quota)
    }

    fn check_block(&self) -> Result<()> {
        if let Some(until) = *lock(&self.blocked_until)
            && until > Utc::now()
        {
            bail!(
                "rate limited until {}",
                until.with_timezone(&Local).format("%H:%M")
            );
        }
        Ok(())
    }

    /// Conditional GET: GitHub does not charge a 304 to the hourly quota.
    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.check_block()?;
        let mut request = self
            .agent
            .get(format!("{}{path}", self.api))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Accept", "application/vnd.github+json");
        if let Some(cached) = lock(&self.cache).get(path) {
            request = request.header("If-None-Match", &cached.etag);
        }
        let mut response = request.call()?;
        self.track_quota(&response);
        if response.status() == 304 {
            let cache = lock(&self.cache);
            let cached = cache.get(path).context("304 without a cached body")?;
            return Ok(serde_json::from_str(&cached.body)?);
        }
        self.check_status(&response)?;
        let etag = header(&response, "etag").map(String::from);
        let body = response.body_mut().read_to_string()?;
        let value = serde_json::from_str(&body)?;
        if let Some(etag) = etag {
            lock(&self.cache).insert(path.to_string(), Cached { etag, body });
        }
        Ok(value)
    }

    fn track_quota(&self, response: &ureq::http::Response<ureq::Body>) {
        let number = |name| header(response, name)?.parse::<u64>().ok();
        if let (Some(limit), Some(remaining), Some(reset)) = (
            number("x-ratelimit-limit"),
            number("x-ratelimit-remaining"),
            number("x-ratelimit-reset").and_then(|at| DateTime::from_timestamp(at as i64, 0)),
        ) {
            *lock(&self.quota) = Some(Quota {
                limit,
                remaining,
                reset,
            });
        }
    }

    fn check_status(&self, response: &ureq::http::Response<ureq::Body>) -> Result<()> {
        let status = response.status().as_u16();
        let retry_after = header(response, "retry-after").and_then(|value| value.parse().ok());
        let exhausted = header(response, "x-ratelimit-remaining") == Some("0");
        match status {
            200..=299 => Ok(()),
            403 | 429 if status == 429 || exhausted || retry_after.is_some() => {
                let reset = header(response, "x-ratelimit-reset")
                    .filter(|_| exhausted)
                    .and_then(|at| at.parse().ok())
                    .and_then(|at| DateTime::from_timestamp(at, 0));
                let wait = TimeDelta::seconds(retry_after.unwrap_or(60));
                *lock(&self.blocked_until) = Some(reset.unwrap_or_else(|| Utc::now() + wait));
                self.check_block()
            }
            401 => bail!("GitHub rejected the token"),
            403 => bail!("the token has no access"),
            404 => bail!("not found, or the token has no access"),
            _ => bail!("GitHub answered {status}"),
        }
    }

    pub fn repo_runs(&self, repo: &str, with_jobs: bool) -> Result<RepoRuns> {
        let page: RunsPage = self.get(&format!(
            "/repos/{repo}/actions/runs?per_page=30&exclude_pull_requests=true"
        ))?;
        let mut jobs = HashMap::new();
        if with_jobs {
            for run in page.workflow_runs.iter().filter(|run| run.is_active()) {
                let path = format!("/repos/{repo}/actions/runs/{}/jobs?per_page=100", run.id);
                jobs.insert(run.id, job_progress(&self.get::<JobsPage>(&path)?.jobs));
            }
        }
        // Finished runs never ask for their jobs again.
        lock(&self.cache).retain(|path, _| {
            !path.starts_with(&format!("/repos/{repo}/actions/runs/"))
                || jobs.keys().any(|id| path.contains(&format!("/{id}/")))
        });
        Ok(RepoRuns {
            runs: page.workflow_runs,
            jobs,
        })
    }

    /// Open pull requests, issues and latest release of every repository in a single request.
    pub fn overviews(&self, repos: &[String]) -> Result<HashMap<String, Overview>> {
        self.check_block()?;
        let fields: String = repos
            .iter()
            .enumerate()
            .filter_map(|(index, repo)| {
                let (owner, name) = repo.split_once('/')?;
                Some(format!(
                    "r{index}: repository(owner: {owner:?}, name: {name:?}) {{ \
                     pullRequests(states: OPEN) {{ totalCount }} \
                     issues(states: OPEN) {{ totalCount }} \
                     latestRelease {{ tagName url }} }} "
                ))
            })
            .collect();
        let mut response = self
            .agent
            .post(format!("{}/graphql", self.api))
            .header("Authorization", format!("Bearer {}", self.token))
            .send_json(json!({ "query": format!("{{ {fields} }}") }))?;
        self.check_status(&response)?;
        let body: Value = response.body_mut().read_json()?;
        if body["data"].is_null() {
            bail!(
                "{}",
                body["errors"][0]["message"]
                    .as_str()
                    .unwrap_or("GraphQL error")
            );
        }
        Ok(parse_overviews(repos, &body["data"]))
    }
}

fn header<'a>(response: &'a ureq::http::Response<ureq::Body>, name: &str) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}

fn parse_overviews(repos: &[String], data: &Value) -> HashMap<String, Overview> {
    repos
        .iter()
        .enumerate()
        .filter_map(|(index, repo)| {
            let node = data
                .get(format!("r{index}"))
                .filter(|node| !node.is_null())?;
            let text = |value: &Value| value.as_str().map(String::from);
            let release = &node["latestRelease"];
            let overview = Overview {
                pulls: node["pullRequests"]["totalCount"].as_u64()?,
                issues: node["issues"]["totalCount"].as_u64()?,
                release: text(&release["tagName"])
                    .zip(text(&release["url"]))
                    .map(|(tag, url)| Release { tag, url }),
            };
            Some((repo.clone(), overview))
        })
        .collect()
}

/// Apps started from Finder do not inherit the shell PATH.
fn gh() -> Command {
    let installed = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
        .into_iter()
        .find(|path| Path::new(path).exists());
    Command::new(installed.unwrap_or("gh"))
}

fn gh_token(user: Option<&str>) -> Result<String> {
    let mut command = gh();
    command.args(["auth", "token", "--hostname", "github.com"]);
    if let Some(user) = user {
        command.args(["--user", user]);
    }
    let output = command.output().context(
        "GitHub CLI not found: run `brew install gh`, then `gh auth login`, or save a token in Settings",
    )?;
    if !output.status.success() {
        bail!("not logged in: run `gh auth login` in a terminal, or save a token in Settings");
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_string())
}

pub fn gh_accounts() -> Vec<String> {
    let Ok(output) = gh().args(["auth", "status", "--json", "hosts"]).output() else {
        return Vec::new();
    };
    let status: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    status["hosts"]["github.com"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|account| account["login"].as_str().map(String::from))
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn run(id: u64, status: &str, conclusion: Option<&str>, minutes: i64) -> Run {
        let started = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        Run {
            id,
            name: Some("Deploy".into()),
            display_title: "Title".into(),
            head_branch: Some("main".into()),
            event: "push".into(),
            status: status.into(),
            conclusion: conclusion.map(Into::into),
            workflow_id: 1,
            html_url: String::new(),
            run_started_at: started,
            updated_at: started + TimeDelta::minutes(minutes),
            actor: None,
        }
    }

    #[test]
    fn state_covers_active_and_finished_runs() {
        let cases = [
            ("in_progress", None, RunState::Running),
            ("queued", None, RunState::Queued),
            ("waiting", None, RunState::Queued),
            ("completed", Some("success"), RunState::Success),
            ("completed", Some("timed_out"), RunState::Failure),
            ("completed", Some("cancelled"), RunState::Neutral),
        ];
        for (status, conclusion, expected) in cases {
            assert_eq!(run(1, status, conclusion, 1).state(), expected, "{status}");
        }
    }

    #[test]
    fn workflow_without_a_name_shows_its_file() {
        let mut unnamed = run(1, "queued", None, 0);
        unnamed.name = Some(".github/workflows/deploy.yaml".into());
        assert_eq!(unnamed.workflow(), "deploy.yaml");
        unnamed.name = Some("Build / Deploy".into());
        assert_eq!(unnamed.workflow(), "Build / Deploy");
    }

    #[test]
    fn expected_duration_is_the_median_and_prefers_the_branch() {
        let mut other_branch = run(5, "completed", Some("success"), 60);
        other_branch.head_branch = Some("stage".into());
        let runs = vec![
            run(1, "completed", Some("success"), 4),
            run(2, "completed", Some("success"), 6),
            run(3, "completed", Some("success"), 30),
            run(4, "completed", Some("failure"), 1),
            other_branch,
        ];
        let mut active = run(9, "in_progress", None, 0);
        assert_eq!(
            expected_duration(&runs, &active),
            Some(TimeDelta::minutes(6))
        );
        active.head_branch = Some("feature".into());
        assert_eq!(
            expected_duration(&runs, &active),
            Some(TimeDelta::minutes(30))
        );
        active.workflow_id = 2;
        assert_eq!(expected_duration(&runs, &active), None);
    }

    #[test]
    fn deploys_exclude_pull_requests_and_other_branches() {
        let branches = ["main".to_string()];
        let mut candidate = run(1, "queued", None, 0);
        assert!(candidate.is_deploy(&branches));
        candidate.event = "pull_request".into();
        assert!(!candidate.is_deploy(&branches));
        candidate.event = "push".into();
        candidate.head_branch = Some("feature".into());
        assert!(!candidate.is_deploy(&branches));
    }

    #[test]
    fn job_progress_names_the_running_step() {
        let page: JobsPage = serde_json::from_value(json!({ "jobs": [
            { "name": "build", "status": "completed" },
            { "name": "deploy", "status": "in_progress", "steps": [
                { "name": "Checkout", "status": "completed" },
                { "name": "Push image", "status": "in_progress" },
            ] },
        ] }))
        .unwrap();
        let progress = job_progress(&page.jobs);
        assert_eq!((progress.done, progress.total), (1, 2));
        assert_eq!(progress.current.as_deref(), Some("deploy › Push image"));
    }

    #[test]
    fn overviews_skip_repositories_without_access() {
        let repos = ["acme/web".to_string(), "acme/secret".to_string()];
        let data = json!({
            "r0": {
                "pullRequests": { "totalCount": 3 },
                "issues": { "totalCount": 0 },
                "latestRelease": null,
            },
            "r1": null,
        });
        let overviews = parse_overviews(&repos, &data);
        assert_eq!(overviews.len(), 1);
        assert_eq!(overviews["acme/web"].pulls, 3);
    }

    /// Needs a `gh` login: `cargo test -- --ignored`.
    #[test]
    #[ignore = "calls the GitHub API"]
    fn unchanged_runs_are_not_charged_to_the_quota() {
        let client = Client::new(&Auth::Gh(None)).unwrap();
        let path = "/repos/cli/cli/actions/runs?per_page=1&status=success&created=2024-01-01";
        client.get::<Value>(path).unwrap();
        let before = client.quota().unwrap().remaining;
        for _ in 0..3 {
            client.get::<Value>(path).unwrap();
        }
        let after = client.quota().unwrap().remaining;
        println!("remaining before {before}, after {after}");
        assert_eq!(before, after);
    }
}
