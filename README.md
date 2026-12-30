<div align="center">

<img src="docs/icon.png" width="112" alt="Onyx icon">

# Onyx

**Your GitHub Actions, at a glance, in the macOS menu bar.**<br>
See what is deploying, at which step, and what broke, across all your repositories.

[![Latest release](https://img.shields.io/github/v/release/NicolaSpadari/onyx?style=flat-square&color=22262d)](https://github.com/NicolaSpadari/onyx/releases/latest)
![macOS 15+](https://img.shields.io/badge/macOS-15%2B%20Apple%20Silicon-22262d?style=flat-square&logo=apple&logoColor=white)
[![Blood](https://img.shields.io/badge/written%20in-Blood-b3202c?style=flat-square)](https://blood-lang.org)
[![License: MIT](https://img.shields.io/badge/license-MIT-22262d?style=flat-square)](LICENSE)
[![BloodPkg](https://bloodpkg.org/badge/nicolaspadari/onyx.svg)](https://bloodpkg.org/pkg/nicolaspadari/onyx/)

[Install](#install) · [Log in](#log-in-with-gh) · [Features](#features) · [Settings](#settings) · [Rate limit](#rate-limit) · [Build](#build)

<br>

<img src="docs/screenshots/cards.png" width="400" alt="Cards view in the dark theme, with two deploys in progress">
&nbsp;
<img src="docs/screenshots/cards-light.png" width="400" alt="Cards view in the light theme">

</div>

## Why

Deploying across repositories means a browser tab for each Actions page. Onyx puts them in one small native
panel: no Electron and no web view.

Onyx is written in [Blood](https://blood-lang.org). The first version, in Rust and GPUI, is on the
[`onyx-rust`](https://github.com/NicolaSpadari/onyx/tree/onyx-rust) branch.

## Features

- **Live runs**: current job and step, finished jobs, and progress estimated from the usual duration.
- **Three views**: cards, a compact list, or the runs of every repository together.
- **Menu bar icon** with the state and the number of active runs.
- **Notifications** when a run ends.
- **Links** to pull requests, issues and the latest release of each repository.
- **Duration bars** with the success rate.
- **Deploy filter**: only the runs on the branches you deploy from.
- **Local checkouts**: the state of your clones, beside their runs.
- **Everything is optional**: toggle each feature, or pick a preset from Minimal to Full.
- Light and dark theme, three sizes, start at login.

<div align="center">
<img src="docs/screenshots/runs.png" width="270" alt="All runs view">
<img src="docs/screenshots/list.png" width="270" alt="List view">
<img src="docs/screenshots/settings.png" width="270" alt="Settings">
<br><sub>Made-up repositories, from <code>script/demo</code>.</sub>
</div>

## Compared with the Rust version

| | Onyx | Onyx in Rust |
| --- | --- | --- |
| Size of the app | **2.4 MB** | 23 MB |
| macOS | 15 or later | 13 or later |

The features and the settings are the same.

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

Onyx uses the login of the [GitHub CLI](https://cli.github.com). If `gh` already works in your terminal there is
nothing to do. Otherwise:

```sh
brew install gh
gh auth login
```

With more than one `gh` account, choose which one to use in Settings.

Without `gh`, save a [personal access token](https://github.com/settings/tokens) there, one that can read your
repositories and their Actions. It is stored in the Keychain.

## Settings

Everything is in the panel, and also in `~/Library/Application Support/Onyx/settings.json`. Edits to the file
apply as soon as you save it:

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

GitHub allows 5,000 requests per hour per user. Onyx checks a repository every 10 seconds while something runs
and every 30 seconds otherwise (`active_secs` and `idle_secs`). It asks only for changes, and GitHub does not count the
answers that say nothing changed. When less than 10% of the quota is left, it slows down by itself.

## Build

Requires an Apple silicon Mac with macOS 15, the Xcode Command Line Tools and Blood 0.0.27.

```sh
blood test
./script/bundle             # dist/Onyx.app, .dmg and .zip
./script/bundle --install   # also replaces the one in /Applications and starts it
./script/demo               # README screenshots, with a fake GitHub and a temporary HOME
```

<details>
<summary>Map of the source</summary>

| File | Role |
| --- | --- |
| `main.blood` | Messages, window, menu bar state |
| `store.blood` | State, polling, answers, notifications |
| `github.blood` | Models and parsing |
| `settings.blood` | Settings file, presets |
| `panel.blood`, `preferences.blood` | The two pages |
| `look.blood`, `mouse.blood` | Colors and controls, cursor and text selection |
| `native.m`, `native.blood` | What `pkg/ui` lacks: menu bar icon, HTTP, processes, notifications, Keychain, login item |

</details>

## License

[MIT](LICENSE)
