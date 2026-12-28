use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, SystemTime},
};

use anyhow::{Context as _, Result, ensure};
use security_framework::passwords;
use serde::{Deserialize, Serialize};

pub const APP_ID: &str = "com.nicolaspadari.onyx";
const KEYCHAIN_ACCOUNT: &str = "github-token";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    #[default]
    Cards,
    List,
    Runs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    Small,
    #[default]
    Medium,
    Large,
}

impl Scale {
    /// Text and spacing are multiples of it.
    pub fn font_size(self) -> f32 {
        match self {
            Self::Small => 12.5,
            Self::Medium => 14.0,
            Self::Large => 16.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Auth {
    /// Token of a `gh` login; `None` follows the account active in `gh`.
    Gh(Option<String>),
    /// Personal access token kept in the Keychain.
    Token,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Features {
    pub runs: bool,
    pub job_progress: bool,
    pub history: bool,
    pub pulls: bool,
    pub issues: bool,
    pub releases: bool,
    pub local: bool,
    pub quota: bool,
    pub notifications: bool,
    pub menu_bar_count: bool,
}

impl Features {
    const NONE: Self = Self {
        runs: false,
        job_progress: false,
        history: false,
        pulls: false,
        issues: false,
        releases: false,
        local: false,
        quota: false,
        notifications: false,
        menu_bar_count: false,
    };

    const MINIMAL: Self = Self {
        runs: true,
        notifications: true,
        menu_bar_count: true,
        ..Self::NONE
    };

    const DEFAULT: Self = Self {
        job_progress: true,
        pulls: true,
        quota: true,
        ..Self::MINIMAL
    };

    /// Named packages, from the settings page.
    pub const PRESETS: [(&str, Self); 5] = [
        ("Minimal", Self::MINIMAL),
        ("Default", Self::DEFAULT),
        (
            "CI",
            Self {
                history: true,
                pulls: false,
                ..Self::DEFAULT
            },
        ),
        (
            "Repositories",
            Self {
                pulls: true,
                issues: true,
                releases: true,
                local: true,
                ..Self::NONE
            },
        ),
        (
            "Full",
            Self {
                history: true,
                issues: true,
                releases: true,
                local: true,
                ..Self::DEFAULT
            },
        ),
    ];
}

impl Default for Features {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub repos: Vec<String>,
    pub view: View,
    pub scale: Scale,
    pub auth: Auth,
    pub active_secs: u64,
    pub idle_secs: u64,
    pub deploys_only: bool,
    pub deploy_branches: Vec<String>,
    pub local_root: String,
    pub features: Features,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            repos: Vec::new(),
            view: View::default(),
            scale: Scale::default(),
            auth: Auth::Gh(None),
            active_secs: 10,
            idle_secs: 30,
            deploys_only: false,
            deploy_branches: ["main", "master", "stage"].map(String::from).to_vec(),
            local_root: String::new(),
            features: Features::default(),
        }
    }
}

fn path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("no config directory")?
        .join("Onyx/settings.json"))
}

/// When the settings file last changed; `None` without a file.
pub fn modified() -> Option<SystemTime> {
    fs::metadata(path().ok()?).ok()?.modified().ok()
}

/// Opens the settings file in the default text editor.
pub fn edit_file() -> Result<()> {
    let status = Command::new("/usr/bin/open")
        .arg("-t")
        .arg(path()?)
        .status()?;
    ensure!(status.success(), "no text editor opened settings.json");
    Ok(())
}

impl Settings {
    /// A missing file means first launch.
    pub fn load() -> Result<Self> {
        let path = path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        Self::parse(&fs::read(&path)?)
    }

    fn parse(json: &[u8]) -> Result<Self> {
        let settings: Self = serde_json::from_slice(json)?;
        for repo in &settings.repos {
            ensure!(
                parse_repo(repo).as_ref() == Some(repo),
                "write the repository {repo:?} as owner/name"
            );
        }
        Ok(settings)
    }

    pub fn save(&self) -> Result<()> {
        let path = path()?;
        fs::create_dir_all(path.parent().context("no settings folder")?)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        Ok(fs::rename(temporary, path)?)
    }

    pub fn active_interval(&self) -> Duration {
        Duration::from_secs(self.active_secs.max(5))
    }

    pub fn idle_interval(&self) -> Duration {
        Duration::from_secs(self.idle_secs.max(10))
    }
}

pub fn save_token(token: &str) -> Result<()> {
    Ok(passwords::set_generic_password(
        APP_ID,
        KEYCHAIN_ACCOUNT,
        token.as_bytes(),
    )?)
}

pub fn load_token() -> Result<String> {
    let bytes = passwords::get_generic_password(APP_ID, KEYCHAIN_ACCOUNT)
        .context("no token saved: add one in Settings")?;
    Ok(String::from_utf8(bytes)?)
}

/// Accepts `owner/name` or a GitHub URL. The names end up in API paths and GraphQL strings.
pub fn parse_repo(input: &str) -> Option<String> {
    let path = input
        .trim()
        .trim_start_matches("https://github.com/")
        .trim_end_matches(".git");
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    let (owner, name) = (parts.next()?, parts.next()?);
    let valid = |part: &str| {
        part.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (valid(owner) && valid(name)).then(|| format!("{owner}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_repo_accepts_names_and_urls() {
        for input in [
            "acme/web",
            " https://github.com/acme/web.git ",
            "https://github.com/acme/web/actions",
        ] {
            assert_eq!(parse_repo(input).as_deref(), Some("acme/web"), "{input}");
        }
    }

    #[test]
    fn parse_repo_rejects_incomplete_or_unsafe_input() {
        for input in ["", "acme", "acme/we\"b", "acme/web?x=1"] {
            assert_eq!(parse_repo(input), None, "{input}");
        }
    }

    #[test]
    fn presets_are_distinct_and_full_has_everything() {
        let presets = Features::PRESETS.map(|(_, features)| features);
        for (index, preset) in presets.iter().enumerate() {
            assert!(!presets[..index].contains(preset));
        }
        let full = serde_json::to_value(presets[4]).unwrap();
        assert!(full.as_object().unwrap().values().all(|on| on == true));
    }

    #[test]
    fn settings_fill_missing_fields_with_defaults() {
        let settings: Settings =
            Settings::parse(br#"{"repos":["acme/web"],"features":{"issues":true}}"#).unwrap();
        assert_eq!(settings.active_secs, 10);
        assert!(settings.features.issues && settings.features.runs);
    }

    #[test]
    fn hand_written_mistakes_are_errors() {
        for json in [r#"{"repos":["acme"]}"#, r#"{"repos":["acme/web",]}"#] {
            assert!(Settings::parse(json.as_bytes()).is_err(), "{json}");
        }
    }
}
