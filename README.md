<div align="center">

<img src="docs/icon.png" width="112" alt="Onyx icon">

# Onyx

**Your GitHub Actions, at a glance, in the macOS menu bar.**<br>
See what is deploying, at which step, and what broke, across all your repositories.

[![Latest release](https://img.shields.io/github/v/release/NicolaSpadari/onyx?style=flat-square&color=22262d)](https://github.com/NicolaSpadari/onyx/releases/latest)
![macOS 13+](https://img.shields.io/badge/macOS-13%2B%20Apple%20Silicon-22262d?style=flat-square&logo=apple&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-22262d?style=flat-square&logo=rust&logoColor=white)
[![License: MIT](https://img.shields.io/badge/license-MIT-22262d?style=flat-square)](LICENSE)
[![GPUI](https://img.shields.io/badge/UI-GPUI-22262d?style=flat-square)](https://gpui.rs)

[Install](#install) · [Log in](#log-in-with-gh) · [Features](#features) · [Settings](#settings) · [Rate limit](#rate-limit) · [Build](#build)

<br>

<img src="docs/screenshots/cards.png" width="400" alt="Cards view in the dark theme, with two deploys in progress">
&nbsp;
<img src="docs/screenshots/cards-light.png" width="400" alt="Cards view in the light theme, with duration bars, issues and releases">

</div>

## Why

Deploying across repositories means a browser tab for each Actions page. Onyx puts them in one small native
panel: no Electron, no web view, and next to no CPU while nothing changes.

## Features

- **Live runs**: current job and step, finished jobs, and progress estimated from the usual duration.
- **Three views**: cards, a compact list, or the runs of every repository together.
- **Menu bar icon** that tells the state by its shape, with the number of active runs.
- **Notifications** when a run ends; click one to open it.
- **Links** to pull requests, issues and the latest release of each repository.
- **Duration bars** with the average time and the success rate.
- **Deploy filter**: only the runs on the branches you deploy from.
- **Local checkouts**: branch, commits ahead and behind, changed files.
- **Everything is optional**: toggle each feature, or pick a preset from Minimal to Full.
- Light and dark theme, three sizes, start at login.

<div align="center">
<img src="docs/screenshots/runs.png" width="270" alt="All runs view">
<img src="docs/screenshots/list.png" width="270" alt="List view">
<img src="docs/screenshots/settings.png" width="270" alt="Settings">
<br><sub>Made-up repositories, from <code>script/demo</code>.</sub>
</div>

## Install

1. Download `Onyx.dmg` from the [latest release](https://github.com/NicolaSpadari/onyx/releases/latest) and drag
   Onyx to Applications.
2. The app is signed but not notarized, so macOS blocks the first launch. Allow it with:

   ```sh
   xattr -dr com.apple.quarantine /Applications/Onyx.app
   ```

3. Log in to GitHub, see below.
4. Open Onyx and add your repositories in Settings.

### Log in with `gh`

Onyx has no login of its own: it uses the one of the [GitHub CLI](https://cli.github.com). If `gh` already works in
your terminal there is nothing to do. Otherwise:

```sh
brew install gh
gh auth login
```

With more than one `gh` account, choose which one to use in Settings → Account.

Without `gh`, choose **Token** there and paste a [personal access token](https://github.com/settings/tokens) that can
read your repositories and their Actions. It is stored in the Keychain. Onyx only reads from GitHub.

## Settings

Everything is in the panel, and also in `~/Library/Application Support/Onyx/settings.json`. Edits to the file apply
as soon as you save it:

```json
{
  "repos": ["acme/storefront", "acme/checkout-api"],
  "view": "cards",
  "scale": "medium",
  "deploys_only": true,
  "deploy_branches": ["main", "stage"]
}
```

## Rate limit

GitHub allows 5,000 requests per hour per user. Onyx checks a repository every 10 seconds while something runs and
every 30 seconds otherwise; both are configurable. It asks only for changes, and GitHub does not count the answers
that say nothing changed. When less than 10% of the quota is left, Onyx slows down by itself.

## Build

Requires Xcode and [Rust](https://rustup.rs); the right toolchain installs itself.

```sh
cargo run -- --open   # development
./script/bundle       # dist/Onyx.app, Onyx.dmg and Onyx.app.zip
```

## Built with

[GPUI](https://gpui.rs), [GPUI Kit](https://github.com/longbridge/gpui-kit),
[tray-icon](https://github.com/tauri-apps/tray-icon) and [Lucide](https://lucide.dev) icons. Inspired by
[RepoBar](https://github.com/steipete/RepoBar).

## License

[MIT](LICENSE)
