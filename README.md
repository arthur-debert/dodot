# dodot

A dotfiles manager designed to adapt to you, rather than the other way around.

- **Minimal structure.** Group files into directories ("packs"); special filenames map to special actions.
- **No mapping required**, unless you want to override the conventions.
- **No apply step, no database.** Symlinks mean edits are always live; git is the source of truth, the filesystem is the state.
- **No tooling changes.** Edit your files however you already do; `git` owns source control end-to-end.
- **Three commands cover daily use:** `status`, `up`, `down`.
- **Correct path handling**, including the macOS-specific awkward bits (XDG vs. `~/.config`, Application Support, plists).

While still featuring the advanced bits when you need them:

- **Shell integration** for sourcing files and managing `$PATH`.
- **OS-level provisioning** via `Brewfile` and `install.sh`.
- **Templates** for per-host config (`.tmpl` / `.template`, Jinja2-style, rendered at deploy time).
- **Secrets** injected from `pass`, 1Password (`op`), Bitwarden (`bw`), `sops`, `gpg`, `age`, the macOS Keychain, or freedesktop Secret Service — plus whole-file `.age` / `.gpg` decryption.
- **Conditional deployment** gated by OS, architecture, or hostname.
- **macOS plists** brought under normal `git diff` review via clean/smudge filters.

## Quick Start

```sh
# Install (Homebrew)
brew install arthur-debert/tools/dodot

# Or from crates.io
cargo install dodot

# Go to your dotfiles repo (or set $DOTFILES_ROOT)
cd ~/dotfiles

# See what dodot will do
dodot status

# Deploy everything (or specific packs)
dodot up
dodot up git nvim

# Wire dodot into your shell startup, then verify it fires.
# Bare `dodot install` only reports; --write applies it.
dodot install --write

# Remove deployments cleanly
dodot down git
```

First time on a repo? `dodot tutorial` walks you through deploying one pack interactively, using your real files, in about ten minutes — nothing changes without an explicit yes.

Deploying a pack and your shell loading it are two different things, and only the second one you actually experience. `dodot up` and `dodot status` report on both; `dodot install --write` is what fixes the second, and it confirms its own work by starting a shell rather than taking your rc file's word for it. Prefer to own the rc line yourself? `eval "$(dodot init-sh)"` still works and is still supported.

## How It Works

dodot discovers directories in your dotfiles root as **packs** and uses file naming conventions to decide what to do with each file:

```text
nvim/
+-- Brewfile    -> homebrew installs neovim, ripgrep, fd
+-- aliases.sh  -> sourced by shell
+-- bin/        -> added to PATH
+-- init.lua    -> symlinked to ~/.config/nvim/init.lua
+-- lua/        -> symlinked wholesale to ~/.config/nvim/lua
```

```sh
$ dodot status nvim

nvim/aliases.sh                  ⚙ not sourced
nvim/bin                         + not in PATH
nvim/init.lua                    ➞ pending
nvim/lua                         ➞ pending
nvim/Brewfile                    ⚙ brew packages not installed
```

Pack-root entries default to `$XDG_CONFIG_HOME/<pack>/<name>` — the pack name namespaces config under XDG, matching the convention modern tools (nvim, helix, ghostty, kitty, …) follow. Files like `~/.bashrc` that legacy tools expect in `$HOME` go through `force_home` (auto-handled for canonical names) or the per-file `home.X` opt-in prefix.

Preview with `dodot up --dry-run`, then deploy:

```sh
$ dodot up nvim

Packs deployed.
nvim/init.lua                    ➞ linked
nvim/lua                         ➞ linked
nvim/aliases.sh                  ⚙ sourced
nvim/Brewfile                    ⚙ installed
```

Edit your config -- changes are immediate:

```sh
vim ~/.gitconfig        # same file as ~/dotfiles/git/gitconfig
```

## Handlers

dodot matches files to handlers by name convention:

<!-- handler-roster:begin -->
| Handler      | Matches                                     | Action                                                                                                                |
| ------------ | ------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| **symlink**  | Most files (default)                        | Symlink under `~/.config/<pack>/`                                                                                     |
| **shell**    | `*.{sh,bash,zsh}` at pack root              | Sourced via shell init script                                                                                         |
| **path**     | `bin/` directories                          | Added to `$PATH`                                                                                                      |
| **homebrew** | `Brewfile`                                  | `brew bundle install`; edits report `older version`, apply with `dodot up --provision-rerun`                          |
| **install**  | `install.sh`, `install.bash`, `install.zsh` | Run once (checksum-tracked); edits report `older version`, apply with `dodot up --provision-rerun`                    |
| **nix**      | `packages.nix`                              | `nix profile install` (shape-agnostic wrapper); edits report `older version`, apply with `dodot up --provision-rerun` |
| **external** | `externals.toml`                            | Fetch each declared file, git repo, or archive into place; re-fetches when its upstream signature moves               |
| **gate**     | `._<label>` files, `_<label>/` dirs         | Drop the file on hosts the label doesn't match (built-in OS/arch labels; define more under `[gates]`)                 |
| **ignore**   | `[mappings] ignore` globs (empty default)   | Drop silently, like `.gitignore`                                                                                      |
| **skip**     | `README`, `LICENSE`, `CHANGELOG`, …         | Not deployed, but reported as `skipped`                                                                               |
<!-- handler-roster:end -->

Symlink targets are resolved smartly:

- Pack-root entries default to `$XDG_CONFIG_HOME/<pack>/<rel_path>` (e.g. `nvim/init.lua` → `~/.config/nvim/init.lua`, `warp/themes/` → `~/.config/warp/themes/`)
- `force_home` blacklist routes canonical legacy tools to `$HOME/.<name>` regardless (ssh, gpg, bashrc, zshrc, etc.)
- Per-file `home.X` prefix opts a single file into `$HOME/.X` placement (e.g. `git/home.gitconfig` → `~/.gitconfig`)
- Per-subtree `_home/` and `_xdg/` directory prefixes route whole groups of files to `$HOME` or `$XDG_CONFIG_HOME` respectively, skipping the pack-name namespace
- Per-file `[symlink.targets]` config maps any pack file to any absolute or XDG-relative path

dodot uses a double-symlink architecture (`~/.config/nvim/init.lua → datastore/... → ~/dotfiles/...`) for clean state management. Edits still flow through both links instantly.

All conventions can be overridden via `.dodot.toml` in the pack or the dotfiles root.

## macOS Plists

dodot brings macOS GUI app preferences (binary `*.plist` files at `~/Library/Preferences/...` and `~/Library/Application Support/<App>/...`) under the same review/diff/cherry-pick workflow as plain-text dotfiles, by translating them through git clean/smudge filters:

- The file in your pack is the binary the app reads.
- What git stores is canonical, alphabetically-sorted XML.
- `git status` and `git diff` show settings changes the way they show every other dotfile change.

Setup is a one-liner per machine plus a single `.gitattributes` line in the repo:

```sh
dodot git-install-filters
echo '*.plist filter=dodot-plist' >> .gitattributes
git add .gitattributes && git commit -m 'enable plist filters'
```

Adopt existing settings with `dodot adopt --into <pack> ~/Library/Preferences/com.app.plist`. The full reference is at `docs/reference/plists.lex`. macOS-only at deploy time; the CLI surface (`dodot plist clean/smudge`) is platform-agnostic.

## Commands

| Command               | Description                                          |
| --------------------- | ---------------------------------------------------- |
| `up`                  | Deploy packs (symlinks, shell, installs)             |
| `down`                | Remove all deployments for packs                     |
| `status`              | Show what dodot will do / has done                   |
| `list`                | List all discovered packs                            |
| `init`                | Create a new pack with template files                |
| `adopt`               | Move existing files into a pack, symlink back        |
| `fill`                | Add template files to an existing pack               |
| `addignore`           | Drop a `.dodotignore` marker (pack-ignore)           |
| `install`             | Wire dodot into your shell startup, and verify it    |
| `init-sh`             | Print shell init script, to wire it up by hand       |
| `config`              | Inspect and modify configuration                     |
| `plist`               | clean/smudge filters for macOS plists (stdin→stdout) |
| `git-install-filters` | Wire plist filters into the repo's `.git/config`     |
| `git-show-filters`    | Print plist filter config snippets without writing   |
| `prompts`             | Inspect/reset dismissed one-time prompts             |

All commands accept pack names as arguments (`dodot up git nvim`) or operate on all packs when run without arguments.

## Configuration

dodot uses a layered TOML configuration:

1. **Built-in defaults** -- sensible conventions for most setups
2. **Root `.dodot.toml`** -- overrides applied to all packs
3. **Pack `.dodot.toml`** -- overrides for a specific pack

```toml
# git/.dodot.toml
[mappings]
shell = ["aliases.sh", "profile.sh"]
ignore = ["scratch.txt"]   # drop entirely (silent, like .gitignore)
skip   = []                # clear defaults to deploy README/LICENSE
```

`mappings.ignore` matches files dodot should drop without a trace; `mappings.skip` matches files that show up in `dodot status` as `skipped` but aren't deployed (defaults cover `README`, `LICENSE`, `CHANGELOG`, and friends).

Generate a starter config with `dodot config gen -o .dodot.toml`.

## Installation

### Homebrew (macOS, Linux)

```sh
brew install arthur-debert/tools/dodot
```

### crates.io

```sh
cargo install dodot
```

### Pre-built binaries

Download from [GitHub Releases](https://github.com/arthur-debert/dodot/releases):

- macOS (Apple Silicon): `dodot-aarch64-apple-darwin.tar.gz`
- Linux x86_64: `dodot-x86_64-unknown-linux-gnu.tar.gz`
- Linux ARM: `dodot-aarch64-unknown-linux-gnu.tar.gz`
- Debian/Ubuntu: `dodot_<version>-1_amd64.deb`, `dodot_<version>-1_arm64.deb`

## Learn More

- `dodot tutorial` — interactive walkthrough on your real dotfiles
- `dodot --help` and `dodot help <command>` — full CLI reference
- [`docs/user/`](docs/user/) — getting started, command-by-command, handlers, templates, secrets, conditional running

## Contributing

Issues and PRs welcome at [github.com/arthur-debert/dodot](https://github.com/arthur-debert/dodot).

### Development

Install Git, Bash and [Nix](https://determinate.systems/nix-installer).
`flake.nix` defines the dev shell: the Rust toolchain from
`rust-toolchain.toml`, cargo-release, Bats, Lefthook, Prettier, markdownlint,
ShellCheck, Python, sccache and Doppler. Prepare a checkout once, then run the
same checks as CI:

```sh
scripts/session-start
scripts/quality
scripts/e2e
```

`scripts/session-start` builds the dev shell and installs the pre-commit hook.
Claude and Codex run it when a session or sub-agent starts. Repository scripts
that need the pinned tools re-run themselves inside the shell
(`scripts/nix-shell.sh`). For interactive work, use `nix develop` or allow the
`.envrc` with direnv.

`scripts/quality` checks JSON, YAML and Markdown formatting, runs ShellCheck,
rustfmt and Clippy, runs the test suite, and builds the API documentation with
warnings denied. `scripts/e2e` builds the release binary and runs the Bats
suite in `tests/e2e/bats/` (`scripts/e2e test_up.bats` runs one file;
`app-bin/e2e` runs it in Docker). `scripts/docs` builds the documentation site
into `site/`; the `Docs` workflow publishes it to [dodot.sh](https://dodot.sh)
from `main`. `bin/gen-docs` regenerates the handler registry page after a
handler changes.

Cargo compiles through sccache (`.cargo/config.toml`). `scripts/cache-env.sh`
chooses its storage: a `dodot` subdirectory of the local cache disk named by
`SCCACHE_DIR` (or the dev-device settings) when it exists, and otherwise the
shared GCS bucket, with the key from `SCCACHE_GCS_KEY` or your Doppler login.
`scripts/check-cache` compiles a probe twice and fails unless sccache wrote it
and read it back.

### Releasing

`dodot-lib` and `dodot` share one version and one `vX.Y.Z` tag. Add release
notes to the `Unreleased` section of `CHANGELOG.md`, then dispatch the
`Release` workflow with an explicit version:

```sh
gh workflow run release.yml --ref main -f version=5.10.1
gh workflow run release.yml --ref main -f version=5.10.1 -f dry_run=true
```

- **prepare** sets the version with cargo-release, dates the changelog's
  `Unreleased` section, commits `release: X.Y.Z`, tags `vX.Y.Z` and checks that
  both crates package (`scripts/release/prepare`). A real release pushes the
  commit to `main` with `RELEASE_TOKEN`.
- **build** runs on native runners: `macos-15` builds, signs and notarizes the
  macOS arm64 binary with rcodesign; `ubuntu-24.04` and `ubuntu-24.04-arm` link
  the Linux binaries with cargo-zigbuild against glibc 2.17, check their loader,
  run them on Ubuntu 22.04 and package the `.deb` files with cargo-deb. The
  Linux tools come from the `release` dev shell.
- **assemble** writes a `.sha256` per asset and renders the Homebrew formula
  from `scripts/release/homebrew-formula.rb.tmpl`.
- **publish** (skipped in a dry run) uploads `dodot-lib` and `dodot` to
  crates.io, pushes the tag, creates the GitHub release from the changelog
  section, and pushes `Formula/dodot.rb` to `arthur-debert/homebrew-tools`.

A dry run pushes nothing and leaves every asset and the rendered formula in the
`release-X.Y.Z` workflow artifact. Every job loads its secrets from Doppler's
`github/prd` config through the repository secret `DOPPLER_TOKEN`, a read-only
service token: `RELEASE_TOKEN`, `CARGO_REGISTRY_TOKEN`, `HOMEBREW_TAP_TOKEN`,
`SCCACHE_GCS_KEY`, the Apple signing certificate (`APPLE_CERTIFICATE`,
`APPLE_CERTIFICATE_PASSWORD`) and the App Store Connect API key
(`ASC_API_ISSUER_ID`, `ASC_API_KEY_ID`, `ASC_API_KEY_BASE64`).

## License

MIT
