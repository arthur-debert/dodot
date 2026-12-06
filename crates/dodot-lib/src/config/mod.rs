//! Configuration system for dodot, powered by clapfig.
//!
//! [`DodotConfig`] is the authoritative schema for all dodot settings.
//! Configuration is loaded from a 3-layer hierarchy:
//!
//! 1. **Compiled defaults** — `#[clapfig(default = ...)]` on struct fields
//! 2. **Root config** — `$DOTFILES_ROOT/.dodot.toml`
//! 3. **Pack config** — `$DOTFILES_ROOT/<pack>/.dodot.toml`
//!
//! [`ConfigManager`] wraps clapfig's `TypedResolver` to provide per-pack
//! config resolution with automatic caching and merging.

use std::path::{Path, PathBuf};

use clapfig::{Boundary, Clapfig, Schema, SearchMode, SearchPath};
use serde::{Deserialize, Serialize};

use crate::handlers::HandlerConfig;
use crate::rules::Rule;
use crate::{DodotError, Result};

/// The complete dodot configuration schema.
///
/// Every setting has a compiled default; an absent table loads as empty.
/// Root and pack `.dodot.toml` files can override any subset.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct DodotConfig {
    pub pack: PackSection,

    pub symlink: SymlinkSection,

    pub path: PathSection,

    pub mappings: MappingsSection,

    pub preprocessor: PreprocessorSection,

    pub shell: ShellSection,

    pub profiling: ProfilingSection,

    pub secret: SecretSection,

    /// User-defined gate labels.
    ///
    /// Each entry maps a label name to a table of `(dimension, value)`
    /// equality checks AND-ed together. For example:
    ///
    /// ```toml
    /// [gates]
    /// laptop  = { hostname = "mbp-arthur" }
    /// arm-mac = { os = "darwin", arch = "aarch64" }
    /// ```
    ///
    /// Labels here merge over the built-in seed (`darwin`, `linux`,
    /// `macos`, `arm64`, `aarch64`, `x86_64`). User entries with the
    /// same name as a built-in shadow the built-in.
    ///
    /// Recognised dimensions: `os`, `arch`, `hostname`, `username`.
    /// Unknown dimensions or empty values are a hard error at config
    /// load time. See [`crate::gates`] and the conditional-running
    /// proposal in `docs/proposals/`.
    // A map of maps is outside the shapes clapfig's derive models, so the
    // field is a free-form value whose shape serde checks, and it is
    // optional because a free-form value has no compiled default. Read it
    // through `DodotConfig::gates`, which treats an absent table as empty.
    #[clapfig(value)]
    gates: Option<std::collections::HashMap<String, std::collections::HashMap<String, String>>>,
}

/// Pack-level settings.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct PackSection {
    /// Glob patterns for files and directories to ignore during pack
    /// discovery and file scanning.
    #[clapfig(default = [
        ".git", ".svn", ".hg", "node_modules", ".DS_Store",
        "*.swp", "*~", "#*#", ".env*", ".terraform"
    ])]
    pub ignore: Vec<String>,

    /// Operating systems on which this pack should run. Empty list (the
    /// default) means "all OSes" — today's behaviour. When set, the
    /// pack is short-circuited at scan time on hosts whose OS is not
    /// in the list, surfacing in `dodot status` as `inactive (os=...)`.
    ///
    /// Values are compared against `dodot.os`, with the alias
    /// `macos = darwin`. Other values pass through unchanged. Only
    /// meaningful at the pack level — root-level `[pack] os` would
    /// gate every pack, so the resolver rejects it (see
    /// `docs/proposals/conditional-running.lex` §5.3).
    #[clapfig(default = [])]
    pub os: Vec<String>,
}

/// Symlink handler settings.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SymlinkSection {
    /// Files/directories that must deploy to `$HOME` instead of
    /// `$XDG_CONFIG_HOME`. Matched against the first path segment
    /// (without leading dot).
    #[clapfig(default = ["ssh", "aws", "kube", "bashrc", "zshrc", "profile", "bash_profile", "bash_login", "bash_logout", "inputrc"])]
    pub force_home: Vec<String>,

    /// Whether `_app/` and `app_aliases` route through the macOS
    /// `~/Library/Application Support` root. Defaults to `true` on
    /// macOS, ignored on other platforms (where `app_support_dir`
    /// always collapses to `xdg_config_home`).
    ///
    /// Setting this to `false` on macOS opts the user into Linux-style
    /// `~/.config` placement for *every* `_app/` and `app_aliases`
    /// entry. `_lib/` is unaffected — it explicitly targets
    /// `~/Library/`.
    ///
    /// See `docs/proposals/macos-paths.lex` §11.2.
    #[clapfig(default = true)]
    pub app_uses_library: bool,

    /// Curated list of GUI-app folder names whose first path segment
    /// routes to `<app_support_dir>/<seg>/<rest>` without requiring a
    /// `_app/` prefix in the pack tree. Capped at 100 entries; see
    /// `docs/proposals/macos-paths.lex` §3.4.
    ///
    /// Matching is case-sensitive (Library folder names are case-sensitive
    /// on macOS) and on the first path segment only.
    #[clapfig(default = ["Code", "Cursor", "Zed", "Emacs"])]
    pub force_app: Vec<String>,

    /// Pack-name → GUI-app folder name rewrites. When the pack name
    /// matches a key here, the resolver's default rule reroutes to
    /// `<app_support_dir>/<value>/<rel_path>`. See
    /// `docs/proposals/macos-paths.lex` §3.3.
    pub app_aliases: std::collections::HashMap<String, String>,

    /// Paths that must not be symlinked for security reasons.
    #[clapfig(default = [
        ".ssh/id_rsa", ".ssh/id_ed25519", ".ssh/id_dsa", ".ssh/id_ecdsa",
        ".ssh/authorized_keys", ".gnupg", ".aws/credentials",
        ".password-store", ".config/gh/hosts.yml",
        ".kube/config", ".docker/config.json"
    ])]
    pub protected_paths: Vec<String>,

    /// Custom per-file symlink target overrides.
    /// Maps relative pack filename to absolute or relative target path.
    /// Absolute paths are used as-is; relative paths are resolved from
    /// `$XDG_CONFIG_HOME`.
    pub targets: std::collections::HashMap<String, String>,

    /// Filename suffixes (without leading dot) that should be detected
    /// as plists for `dodot git-install-filters` adopt hints and the
    /// `.gitattributes` line. Defaults to `["plist"]`. Some apps store
    /// plists with non-standard suffixes (`.binplist`, `.savedState`,
    /// etc.); register additional extensions here to flow them through
    /// the same clean/smudge pipeline.
    ///
    /// Comparison is case-insensitive, matching the existing detection
    /// behavior. Honors the standard root → pack inheritance.
    /// See `docs/proposals/plists.lex` §8.1.
    #[clapfig(default = ["plist"])]
    pub plist_extensions: Vec<String>,
}

/// PATH handler settings.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct PathSection {
    /// Automatically add execute permissions (`+x`) to files inside
    /// `bin/` directories staged by the path handler.
    ///
    /// # Rationale
    ///
    /// Files placed in a `bin/` directory are there because the pack
    /// author intends them as executables — the directory's purpose is
    /// to expose commands via `$PATH`. However, execute bits can be
    /// lost in common workflows:
    ///
    /// - **Git on macOS** defaults to `core.fileMode = false`, so
    ///   cloned repos may have `0o644` on scripts.
    /// - **Manual file creation** often forgets `chmod +x`.
    ///
    /// Without `+x` the shell finds the file via PATH lookup but fails
    /// with "permission denied" — a confusing error when the file is
    /// clearly in the right place.
    ///
    /// With this option enabled (the default), `dodot up` ensures every
    /// file in a path-handler directory is executable, matching the
    /// user's intent. Files that are already executable are left
    /// untouched. Failures are reported as warnings, not hard errors.
    ///
    /// Set to `false` if you have `bin/` files that intentionally
    /// should not be executable (e.g. data files or library scripts
    /// sourced by other scripts).
    #[clapfig(default = true)]
    pub auto_chmod_exec: bool,
}

/// Preprocessing pipeline settings.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct PreprocessorSection {
    /// Global kill switch for all preprocessing.
    #[clapfig(default = true)]
    pub enabled: bool,

    pub template: PreprocessorTemplateSection,

    pub age: PreprocessorAgeSection,

    pub gpg: PreprocessorGpgSection,
}

/// Template preprocessor settings.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct PreprocessorTemplateSection {
    /// File extensions that trigger template rendering. Each extension
    /// is matched as a suffix (e.g. `"tmpl"` matches `config.toml.tmpl`).
    #[clapfig(default = ["tmpl", "template"])]
    pub extensions: Vec<String>,

    /// User-defined variables, accessible as bare names in templates
    /// (e.g. `name = "Alice"` makes `{{ name }}` render as `Alice`).
    ///
    /// Reserved: `dodot` and `env` are built-in namespaces; using them
    /// as var names is a hard error. It is raised when the
    /// preprocessing pipeline is constructed — on any command that
    /// plans packs — not when this file is parsed, so a config-only
    /// command will read the offending value without complaint.
    pub vars: std::collections::HashMap<String, String>,

    /// Glob patterns for source files whose reverse-merge should be
    /// skipped. Templates matching are still rendered on `dodot up` and
    /// tracked in the divergence cache, but `dodot transform check` and
    /// the clean filter both bypass the burgertocow reverse-merge step
    /// (echo stdin / report-only). Useful for templates that are mostly
    /// dynamic — the heuristic degrades there and produces more conflict
    /// markers than usable diffs.
    ///
    /// Patterns are matched against the source path's filename component
    /// (e.g. `"complex-config.toml.tmpl"`, `"*.gen.tmpl"`).
    #[clapfig(default = [])]
    pub no_reverse: Vec<String>,
}

/// `age` whole-file decryption preprocessor settings
/// (`docs/proposals/secrets.lex` §4).
///
/// Default-disabled so a fresh dodot install never shells out to
/// `age` against random files; users opt in by flipping `enabled =
/// true` in their root `.dodot.toml`. The identity path defaults to
/// `~/.config/age/identity.txt` (the conventional `age-keygen`
/// destination); set explicitly when storing keys elsewhere or
/// rotating identities per-pack.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct PreprocessorAgeSection {
    /// Whether `*.age` files are matched and decrypted on `dodot
    /// up`. Default false — opt-in posture mirrors the
    /// `[secret.providers.*]` blocks.
    #[clapfig(default = false)]
    pub enabled: bool,

    /// File extensions that trigger age decryption. Same shape as
    /// `template.extensions`; multi-extension config is mostly
    /// useful for users whose conventions diverge (e.g. `.age.txt`).
    #[clapfig(default = ["age"])]
    pub extensions: Vec<String>,

    /// Path to the age identity file. Empty (the default) defers to
    /// the runtime: `$AGE_IDENTITY` env var, then
    /// `~/.config/age/identity.txt`.
    #[clapfig(default = "")]
    pub identity: String,
}

/// `gpg` whole-file decryption preprocessor settings
/// (`docs/proposals/secrets.lex` §4).
///
/// Same opt-in posture as `age`. gpg picks up its identity from
/// gpg-agent so there's no `identity` field — auth is the user's
/// existing gpg setup, not dodot's job to configure.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct PreprocessorGpgSection {
    /// Whether `*.gpg` files are matched and decrypted on
    /// `dodot up`. Default false — opt-in.
    #[clapfig(default = false)]
    pub enabled: bool,

    /// File extensions that trigger gpg decryption. Default
    /// `["gpg"]` only. **Do not include `asc` here unless your
    /// dotfiles repo only stores ASCII-armored *encrypted*
    /// payloads under that suffix.** `.asc` is conventionally used
    /// for armored *public keys* and *detached signatures* (release
    /// signatures, package-manager keys), neither of which gpg
    /// will decrypt; routing them through `gpg --decrypt` produces
    /// confusing failures. Users storing armored encrypted
    /// payloads as `.asc` opt in by setting
    /// `extensions = ["gpg", "asc"]` explicitly.
    #[clapfig(default = ["gpg"])]
    pub extensions: Vec<String>,
}

/// Generated-init-script settings. Root-only — the init script is one
/// global file, so a per-pack override would have nothing to scope to.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct ShellSection {
    /// Whether the generated `dodot-init.sh` opens with Homebrew's
    /// environment, captured from `brew shellenv` when `dodot up`
    /// regenerates the script.
    ///
    /// - `"auto"` (default) — emit the block whenever this host has an
    ///   executable `brew` under a known prefix, on macOS or on Linux
    ///   (`/home/linuxbrew/.linuxbrew` and `~/.linuxbrew` are probed
    ///   alongside the macOS prefixes). Nothing is emitted when brew is
    ///   absent; the next `dodot up` picks it up once installed.
    /// - `"off"` — never emit it. Reach for this if you bootstrap
    ///   Homebrew yourself, or want nothing but dodot's own PATH lines
    ///   in the init script.
    ///
    /// The block is emitted verbatim and *first*, above dodot's PATH
    /// additions, so pack contributions stay the last word. On macOS it
    /// is also the one thing dodot puts on the shell startup path that
    /// spends processes: brew's own block re-execs `path_helper`, about
    /// 2-3 ms per shell start. A Linux capture has no `path_helper`
    /// line — it is plain `export` statements — so a Linux shell spends
    /// no processes on it. The capture itself (`brew shellenv`, twice)
    /// runs only at `dodot up`/`down` and is cached in the datastore,
    /// so both hook shapes pay a shell the same. See
    /// `docs/proposals/shell-hookup-ergonomics.lex` §4 and
    /// [`crate::shell::homebrew`] for the cost breakdown.
    #[clapfig(default = "auto")]
    pub homebrew: String,
}

/// Shell-init profiling settings. Root-only — per-pack overrides are
/// meaningless (the init script is one thing; you can't half-profile it).
///
/// See `docs/proposals/profiling.lex` for the full design.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct ProfilingSection {
    /// Whether the generated `dodot-init.sh` carries the timing wrapper
    /// around each `source` and PATH line. When false, the init script
    /// carries no timing instrumentation at all. When true, bash 5+ /
    /// zsh sessions emit one TSV per shell startup under
    /// `<data_dir>/probes/shell-init/`; older shells fall through to
    /// the no-op path even with the wrapper present.
    #[clapfig(default = true)]
    pub enabled: bool,

    /// Maximum number of `<data_dir>/probes/shell-init/profile-*.tsv`
    /// files to retain. Older files are pruned at the end of every
    /// `dodot up`. At ~4 KB per run, the default budget is roughly
    /// 400 KB on disk.
    #[clapfig(default = 100)]
    pub keep_last_runs: usize,
}

/// Secret-handling settings (`docs/proposals/secrets.lex`).
///
/// Top-level kill switch + per-provider blocks. Disabling the
/// section globally (`[secret] enabled = false`) is equivalent to
/// disabling every provider; templates that call `secret(...)` then
/// surface a "no providers configured" render error.
///
/// **This section is root-only.** Unlike most config sections, the
/// `[secret]` block is always read from the root `.dodot.toml`;
/// per-pack overrides are ignored. Secret tooling
/// (`$PASSWORD_STORE_DIR`, `OP_SERVICE_ACCOUNT_TOKEN`, the binaries
/// themselves) is a property of the user's environment, not of any
/// individual pack — a pack-level override would invalidate the
/// once-per-run preflight contract (`secrets.lex` §5.4) and would
/// surface as confusing "secret X probed under config A but
/// resolved under config B" failures. Treat the root section as the
/// single source of truth.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretSection {
    /// Master switch. Default true; flip to false to disable all
    /// secret resolution without removing the per-provider blocks.
    #[clapfig(default = true)]
    pub enabled: bool,

    pub providers: SecretProvidersSection,
}

/// Per-provider configuration. Each block has an `enabled` flag plus
/// any provider-specific knobs (e.g. `pass.store_dir`). Providers
/// disabled here are not registered in the runtime
/// `SecretRegistry`; references to their schemes raise
/// "no provider for scheme" at resolution time.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProvidersSection {
    pub pass: SecretProviderPass,

    pub op: SecretProviderOp,

    pub bw: SecretProviderBw,

    pub sops: SecretProviderSops,

    pub keychain: SecretProviderKeychain,

    /// Note the TOML key here is `secret_tool` (underscore), even
    /// though the scheme prefix in `secret(...)` references is
    /// `secret-tool:` (hyphen, matching the binary name). The
    /// reason: clapfig's `Schema` derive maps each TOML key 1:1 to
    /// a Rust struct field name, and Rust identifiers can't contain
    /// hyphens — `pub secret-tool: ...` won't compile. TOML
    /// itself accepts bare hyphenated keys; it's the Rust-side
    /// field-name constraint that forces the underscore form.
    /// User-facing error messages translate via
    /// [`crate::secret::registry::scheme_to_config_key`] so a
    /// "no provider for scheme `secret-tool`" hint suggests the
    /// correct `[secret.providers.secret_tool]` block.
    pub secret_tool: SecretProviderSecretTool,
}

/// `pass` (password-store) provider config.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderPass {
    /// Whether the `pass:` scheme is registered. Default false —
    /// users opt in explicitly so a freshly-installed dodot doesn't
    /// shell out to `pass` on every render.
    #[clapfig(default = false)]
    pub enabled: bool,

    /// Override `$PASSWORD_STORE_DIR`. Empty (the default) leaves
    /// dodot reading the env var, which falls back to
    /// `$HOME/.password-store`.
    #[clapfig(default = "")]
    pub store_dir: String,
}

/// `op` (1Password CLI) provider config.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderOp {
    /// Whether the `op://` scheme is registered. Default false —
    /// same opt-in posture as `pass`.
    #[clapfig(default = false)]
    pub enabled: bool,
}

/// `bw` (Bitwarden CLI) provider config.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderBw {
    /// Whether the `bw:` scheme is registered. Default false —
    /// same opt-in posture as `pass` and `op`.
    #[clapfig(default = false)]
    pub enabled: bool,
}

/// `sops` (Mozilla SOPS) provider config.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderSops {
    /// Whether the `sops:` scheme is registered. Default false —
    /// same opt-in posture as the other providers.
    #[clapfig(default = false)]
    pub enabled: bool,
}

/// `keychain` (macOS Keychain via `security`) provider config.
///
/// macOS-only; on other platforms the provider's `probe()`
/// surfaces `NotInstalled` with a "use secret-tool instead"
/// pointer. Default `enabled = false` matches the rest of the
/// secret providers — opt-in posture.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderKeychain {
    #[clapfig(default = false)]
    pub enabled: bool,
}

/// `secret-tool` (freedesktop Secret Service via `secret-tool`)
/// provider config.
///
/// Linux-first; on macOS the provider's `probe()` redirects users
/// to the `keychain` provider. Default `enabled = false`. The
/// scheme prefix in references is `secret-tool:` (hyphen) — see
/// the comment on `SecretProvidersSection::secret_tool` for the
/// reason the config field uses the underscore form instead.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderSecretTool {
    #[clapfig(default = false)]
    pub enabled: bool,
}

/// File-to-handler mapping patterns.
#[derive(Schema, Debug, Clone, Serialize, Deserialize)]
pub struct MappingsSection {
    /// Directory name pattern for PATH handler.
    #[clapfig(default = "bin")]
    pub path: String,

    /// Filename patterns for install scripts.
    ///
    /// The extension selects the interpreter used to run the script
    /// (`.sh`/`.bash` → `bash`, `.zsh` → `zsh`); see the install handler
    /// for the exact mapping.
    #[clapfig(default = ["install.sh", "install.bash", "install.zsh"])]
    pub install: Vec<String>,

    /// Filename patterns for shell scripts to source at login.
    ///
    /// Default: any `*.sh`/`*.bash`/`*.zsh` file at a pack's root is
    /// sourced. The convention in hand-curated dotfile repos
    /// (holman, mathiasbynens, paulirish, …) is that loose shell
    /// files at the top of a pack — `aliases.sh`, `path.zsh`,
    /// `functions.bash`, `50_prompt.sh` — exist to be sourced into
    /// the interactive shell. The wildcard captures every name that
    /// follows that convention without forcing the pack author to
    /// rename files to a fixed allowlist.
    ///
    /// Recursion safety: pack scanning is depth-1, so a nested
    /// `hypr/scripts/foo.sh` (a window-manager helper invoked by
    /// another tool, not the shell) is not pulled in by this rule —
    /// it falls through to the symlink handler the same way every
    /// other nested file does.
    ///
    /// Precedence: `install.sh` (handled by the install handler at
    /// priority 20) wins over this rule (priority 10) regardless of
    /// list order, so the install hook is never accidentally
    /// sourced.
    ///
    /// Sourced files run *in the user's shell* (whichever shell reads
    /// `dodot-init.sh`), so `.zsh` files will only parse cleanly in zsh
    /// sessions and `.bash` files in bash sessions. `.sh` is the
    /// portable bucket for snippets that work in either.
    #[clapfig(default = ["*.sh", "*.bash", "*.zsh"])]
    pub shell: Vec<String>,

    /// Filename pattern for Homebrew Brewfile.
    #[clapfig(default = "Brewfile")]
    pub homebrew: String,

    /// Filename pattern for the Nix handler's per-pack manifest.
    ///
    /// Matched at pack root. The file is a Nix expression evaluating
    /// to a list of derivations, a bare derivation, or an attribute
    /// set of derivations — see the `nix` handler reference for the
    /// supported shapes.
    #[clapfig(default = "packages.nix")]
    pub nix: String,

    /// Filename patterns for the externals handler.
    ///
    /// The file declares one TOML section per external resource (a
    /// remote file, a git-repo, an archive). See the
    /// [`externals`](crate::handlers::externals) handler for the
    /// per-entry schema.
    #[clapfig(default = ["externals.toml"])]
    pub externals: Vec<String>,

    /// Filename patterns to drop from handler processing entirely.
    /// Matches are silent: nothing surfaces in `dodot status`, mirroring
    /// `.gitignore`'s mental model. Defaults are empty; common build /
    /// VCS clutter is already covered by `[pack] ignore` (which also
    /// stops discovery).
    #[clapfig(default = [])]
    pub ignore: Vec<String>,

    /// Filename patterns routed to the `skip` filter handler.
    /// Matched case-insensitively against the basename. Sits at
    /// priority 50, above every precise mapping (priority 10) and the
    /// catchall symlink (priority 0), so a match suppresses *all*
    /// downstream handlers — not just the catchall. Matches surface in
    /// `dodot status` as "skipped"; no executable intent is produced.
    /// The defaults cover the common documentation/legal files that
    /// packs ship alongside real config; clear the list (or override
    /// per-pack) to deploy a README intentionally.
    #[clapfig(default = [
        "README", "README.*",
        "LICENSE", "LICENSE.*",
        "CHANGELOG", "CHANGELOG.*",
        "CONTRIBUTING", "CONTRIBUTING.*",
        "AUTHORS", "AUTHORS.*",
        "NOTICE", "NOTICE.*",
        "COPYING", "COPYING.*",
    ])]
    pub skip: Vec<String>,

    /// Glob-pattern → gate-label map. Each pack-relative path matched
    /// by a glob inherits the named gate; failing predicates drop the
    /// file the same way a filename suffix would. Useful for repos
    /// that can't rename files.
    ///
    /// ```toml
    /// [mappings.gates]
    /// "install-mac.sh"  = "darwin"
    /// "Brewfile"        = "darwin"
    /// ```
    ///
    /// **Scope**: glob patterns match the top-level entries the scanner
    /// surfaces (depth-1 of the pack root) — the same shape every
    /// other rule grammar matches against. Globs containing path
    /// separators (`"setup/*.sh"`) match only when the corresponding
    /// top-level dir is what the scanner returns; the symlink handler's
    /// nested recursion is intentionally gate-unaware (same posture as
    /// directory-segment gates inside routing prefixes — see
    /// `docs/proposals/conditional-running.lex` §8.8).
    ///
    /// **Conflict guard**: a file that carries both a filename gate
    /// (`._<label>`) and a matching `[mappings.gates]` entry is a
    /// hard error — one source of truth. The check fires in both the
    /// `up` and `status` paths.
    ///
    /// **Determinism**: when multiple globs match a single file, the
    /// first match wins under lexicographic pattern order. Invalid
    /// glob patterns are a hard error at scan time.
    pub gates: std::collections::HashMap<String, String>,
}

// ── Conversions ─────────────────────────────────────────────────

impl DodotConfig {
    /// The user-defined gate labels (`[gates]`); empty when no layer sets any.
    pub fn gates(
        &self,
    ) -> &std::collections::HashMap<String, std::collections::HashMap<String, String>> {
        static EMPTY: std::sync::LazyLock<
            std::collections::HashMap<String, std::collections::HashMap<String, String>>,
        > = std::sync::LazyLock::new(std::collections::HashMap::new);
        self.gates.as_ref().unwrap_or(&EMPTY)
    }

    /// Convert to the handler-relevant config subset.
    pub fn to_handler_config(&self) -> HandlerConfig {
        HandlerConfig {
            force_home: self.symlink.force_home.clone(),
            // `force_app` and `app_aliases` always pass through to the
            // resolver. On non-macOS (and on macOS with
            // `app_uses_library = false`) the `app_support_dir` accessor
            // already collapses to `xdg_config_home`, so the routing is
            // mechanically correct without an extra branch here.
            force_app: self.symlink.force_app.clone(),
            app_aliases: self.symlink.app_aliases.clone(),
            protected_paths: self.symlink.protected_paths.clone(),
            targets: self.symlink.targets.clone(),
            auto_chmod_exec: self.path.auto_chmod_exec,
            pack_ignore: self.pack.ignore.clone(),
        }
    }
}

/// Generate rules from the mappings section.
///
/// This produces the default rule set that maps filename patterns to
/// handlers.
pub fn mappings_to_rules(mappings: &MappingsSection) -> Vec<Rule> {
    use std::collections::HashMap;

    let mut rules = Vec::new();

    // Path handler (directory pattern with trailing slash convention)
    if !mappings.path.is_empty() {
        let pattern = if mappings.path.ends_with('/') {
            mappings.path.clone()
        } else {
            format!("{}/", mappings.path)
        };
        rules.push(Rule {
            pattern,
            handler: "path".into(),
            priority: 10,
            case_insensitive: false,
            options: HashMap::new(),
        });
    }

    // Install handler — priority 20 so the exact-name install hook
    // wins over the priority-10 `*.sh|*.zsh|*.bash` shell glob,
    // regardless of rule insertion order. Without this, a user who
    // overrides `mappings.shell` to include a literal pattern that
    // happens to also match an install filename could silently turn
    // their install hook into a sourced shell script.
    for pattern in &mappings.install {
        if !pattern.is_empty() {
            rules.push(Rule {
                pattern: pattern.clone(),
                handler: "install".into(),
                priority: 20,
                case_insensitive: false,
                options: HashMap::new(),
            });
        }
    }

    for pattern in &mappings.shell {
        if !pattern.is_empty() {
            rules.push(Rule {
                pattern: pattern.clone(),
                handler: "shell".into(),
                priority: 10,
                case_insensitive: false,
                options: HashMap::new(),
            });
        }
    }

    if !mappings.homebrew.is_empty() {
        rules.push(Rule {
            pattern: mappings.homebrew.clone(),
            handler: "homebrew".into(),
            priority: 10,
            case_insensitive: false,
            options: HashMap::new(),
        });
    }

    // Nix handler — same shape as homebrew (pack-root manifest,
    // priority 10). The default `packages.nix` is precise enough that
    // priority 10 doesn't collide with anything in the default
    // ruleset.
    if !mappings.nix.is_empty() {
        rules.push(Rule {
            pattern: mappings.nix.clone(),
            handler: "nix".into(),
            priority: 10,
            case_insensitive: false,
            options: HashMap::new(),
        });
    }

    // Externals handler — priority 20 so the precise `externals.toml`
    // match wins over any user-overridden `*.toml`-ish shell glob.
    for pattern in &mappings.externals {
        if !pattern.is_empty() {
            rules.push(Rule {
                pattern: pattern.clone(),
                handler: "external".into(),
                priority: 20,
                case_insensitive: false,
                options: HashMap::new(),
            });
        }
    }

    // Ignore patterns: route to the `ignore` filter handler. Priority
    // 100 means they win over every other rule, including the catchall
    // and the visible `skip` filter — a file the user said to drop is
    // dropped, full stop.
    for pattern in &mappings.ignore {
        if !pattern.is_empty() {
            rules.push(Rule {
                pattern: pattern.clone(),
                handler: crate::handlers::HANDLER_IGNORE.into(),
                priority: 100,
                case_insensitive: false,
                options: HashMap::new(),
            });
        }
    }

    // Skip patterns: route to the `skip` filter handler. Matched
    // case-insensitively so README/Readme/readme all hit one rule.
    // Priority 50 sits above precise mappings (10) so README-like
    // files cannot be accidentally claimed by `mappings.shell` or
    // similar, but below `ignore` (100) so silent-drop wins when
    // both apply. Files surface in `dodot status` as `skipped`.
    for pattern in &mappings.skip {
        if !pattern.is_empty() {
            rules.push(Rule {
                pattern: pattern.clone(),
                handler: crate::handlers::HANDLER_SKIP.into(),
                priority: 50,
                case_insensitive: true,
                options: HashMap::new(),
            });
        }
    }

    // Catchall: everything else goes to symlink (lowest priority)
    rules.push(Rule {
        pattern: "*".into(),
        handler: "symlink".into(),
        priority: 0,
        case_insensitive: false,
        options: HashMap::new(),
    });

    rules
}

// ── ConfigManager ───────────────────────────────────────────────

/// Manages configuration loading and per-pack resolution.
///
/// Wraps clapfig's `TypedResolver` to provide cached, merged config
/// resolution. Call [`config_for_pack`](ConfigManager::config_for_pack)
/// for each pack — the root `.dodot.toml` is read once and cached.
pub struct ConfigManager {
    resolver: clapfig::TypedResolver<DodotConfig>,
    dotfiles_root: PathBuf,
}

impl ConfigManager {
    /// Create a new config manager for the given dotfiles root.
    ///
    /// Builds a clapfig Resolver that searches for `.dodot.toml` files
    /// using ancestor-walk from the resolve point up to (and including)
    /// the dotfiles root, identified by its `.git` directory. This
    /// prevents stray `.dodot.toml` files above the repo from leaking in.
    pub fn new(dotfiles_root: &Path) -> Result<Self> {
        let resolver = Clapfig::typed::<DodotConfig>()
            .app_name("dodot")
            .file_name(".dodot.toml")
            .search_paths(vec![SearchPath::Ancestors(Boundary::Marker(".git"))])
            .search_mode(SearchMode::Merge)
            .no_env()
            .build_resolver()
            .map_err(|e| DodotError::Config(format!("failed to build config resolver: {e}")))?;

        Ok(Self {
            resolver,
            dotfiles_root: dotfiles_root.to_path_buf(),
        })
    }

    /// Load the root-level configuration (no pack override).
    ///
    /// Rejects root-level `[pack] os` since gating every pack from
    /// the root would silently neutralise the dotfiles repo for
    /// hosts not in the list — almost always a misconfiguration.
    /// `[pack] os` is meaningful at pack-level only.
    pub fn root_config(&self) -> Result<DodotConfig> {
        let cfg = self
            .resolver
            .resolve_at(&self.dotfiles_root)
            .map_err(|e| DodotError::Config(format!("failed to load root config: {e}")))?;
        if !cfg.pack.os.is_empty() {
            return Err(DodotError::Config(format!(
                "root-level `[pack] os` is not allowed (found `os = {:?}` in \
                 the root .dodot.toml). `[pack] os` is a pack-level key — \
                 move it into the specific pack's .dodot.toml.",
                cfg.pack.os
            )));
        }
        Ok(cfg)
    }

    /// Load merged configuration for a specific pack.
    ///
    /// Resolves by walking from `pack_path` up through ancestors,
    /// merging any `.dodot.toml` files found along the way (including
    /// the root config). Results are cached by absolute path.
    pub fn config_for_pack(&self, pack_path: &Path) -> Result<DodotConfig> {
        self.resolver
            .resolve_at(pack_path)
            .map_err(|e| DodotError::Config(format!("failed to load pack config: {e}")))
    }

    pub fn dotfiles_root(&self) -> &Path {
        &self.dotfiles_root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::Fs;
    use crate::testing::TempEnvironment;

    #[test]
    fn default_config_has_expected_values() {
        let env = TempEnvironment::builder().build();
        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();

        // ── pack.ignore defaults ────────────────────────────────
        let expected_ignore: Vec<String> = vec![
            ".git",
            ".svn",
            ".hg",
            "node_modules",
            ".DS_Store",
            "*.swp",
            "*~",
            "#*#",
            ".env*",
            ".terraform",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(cfg.pack.ignore, expected_ignore);

        // ── symlink.force_home defaults ─────────────────────────
        let expected_force_home: Vec<String> = vec![
            "ssh",
            "aws",
            "kube",
            "bashrc",
            "zshrc",
            "profile",
            "bash_profile",
            "bash_login",
            "bash_logout",
            "inputrc",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(cfg.symlink.force_home, expected_force_home);

        // ── symlink.protected_paths defaults ────────────────────
        let expected_protected: Vec<String> = vec![
            ".ssh/id_rsa",
            ".ssh/id_ed25519",
            ".ssh/id_dsa",
            ".ssh/id_ecdsa",
            ".ssh/authorized_keys",
            ".gnupg",
            ".aws/credentials",
            ".password-store",
            ".config/gh/hosts.yml",
            ".kube/config",
            ".docker/config.json",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(cfg.symlink.protected_paths, expected_protected);

        // ── symlink.targets defaults ────────────────────────────
        assert!(cfg.symlink.targets.is_empty());

        // ── path defaults ──────────────────────────────────────
        assert!(cfg.path.auto_chmod_exec);

        // ── mappings defaults ───────────────────────────────────
        assert_eq!(cfg.mappings.path, "bin");
        assert_eq!(
            cfg.mappings.install,
            vec!["install.sh", "install.bash", "install.zsh"]
        );
        assert_eq!(cfg.mappings.homebrew, "Brewfile");
        assert_eq!(cfg.mappings.nix, "packages.nix");
        assert_eq!(cfg.mappings.shell, vec!["*.sh", "*.bash", "*.zsh"]);
        assert_eq!(cfg.mappings.externals, vec!["externals.toml"]);
        assert!(cfg.mappings.ignore.is_empty());
        assert!(
            cfg.mappings.skip.iter().any(|p| p == "README"),
            "skip defaults should include documentation/legal patterns: {:?}",
            cfg.mappings.skip
        );

        // ── shell defaults ──────────────────────────────────────
        assert_eq!(cfg.shell.homebrew, "auto");

        // ── profiling defaults ──────────────────────────────────
        assert!(cfg.profiling.enabled);
        assert_eq!(cfg.profiling.keep_last_runs, 100);
    }

    #[test]
    fn shell_homebrew_overridable_and_validated() {
        let env = TempEnvironment::builder().build();
        env.fs
            .write_file(
                &env.dotfiles_root.join(".dodot.toml"),
                b"[shell]\nhomebrew = \"off\"\n",
            )
            .unwrap();

        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();
        assert_eq!(cfg.shell.homebrew, "off");
        assert_eq!(
            crate::shell::BrewBootstrapMode::parse(&cfg.shell.homebrew).unwrap(),
            crate::shell::BrewBootstrapMode::Off
        );
    }

    #[test]
    fn profiling_section_overridable() {
        let env = TempEnvironment::builder().build();
        env.fs
            .write_file(
                &env.dotfiles_root.join(".dodot.toml"),
                b"[profiling]\nenabled = false\nkeep_last_runs = 25\n",
            )
            .unwrap();

        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();
        assert!(!cfg.profiling.enabled);
        assert_eq!(cfg.profiling.keep_last_runs, 25);
    }

    #[test]
    fn root_config_overrides_defaults() {
        let env = TempEnvironment::builder().build();

        env.fs
            .write_file(
                &env.dotfiles_root.join(".dodot.toml"),
                br#"
[mappings]
install = ["setup.sh"]
homebrew = "MyBrewfile"
"#,
            )
            .unwrap();

        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();

        assert_eq!(cfg.mappings.install, vec!["setup.sh"]);
        assert_eq!(cfg.mappings.homebrew, "MyBrewfile");
        assert_eq!(cfg.mappings.path, "bin");
    }

    #[test]
    fn pack_config_overrides_root() {
        let env = TempEnvironment::builder()
            .pack("vim")
            .file("vimrc", "x")
            .config(
                r#"
[pack]
ignore = ["*.bak"]

[mappings]
install = ["vim-setup.sh"]
"#,
            )
            .done()
            .build();

        env.fs
            .write_file(
                &env.dotfiles_root.join(".dodot.toml"),
                br#"
[mappings]
install = ["install.sh"]
homebrew = "RootBrewfile"
"#,
            )
            .unwrap();

        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();

        let root_cfg = mgr.root_config().unwrap();
        assert_eq!(root_cfg.mappings.install, vec!["install.sh"]);

        let pack_path = env.dotfiles_root.join("vim");
        let pack_cfg = mgr.config_for_pack(&pack_path).unwrap();
        assert_eq!(pack_cfg.mappings.install, vec!["vim-setup.sh"]); // overridden
        assert_eq!(pack_cfg.mappings.homebrew, "RootBrewfile"); // inherited
        assert_eq!(pack_cfg.pack.ignore, vec!["*.bak"]); // from pack
    }

    #[test]
    fn mappings_to_rules_produces_expected_rules() {
        let mappings = MappingsSection {
            path: "bin".into(),
            install: vec!["install.sh".into(), "install.zsh".into()],
            shell: vec!["aliases.sh".into(), "profile.sh".into()],
            homebrew: "Brewfile".into(),
            nix: "packages.nix".into(),
            externals: vec!["externals.toml".into()],
            ignore: vec!["*.tmp".into()],
            skip: vec![],
            gates: std::collections::HashMap::new(),
        };

        let rules = mappings_to_rules(&mappings);

        assert_eq!(rules.len(), 10, "rules: {rules:#?}");

        let handler_names: Vec<&str> = rules.iter().map(|r| r.handler.as_str()).collect();
        assert!(handler_names.contains(&"path"));
        assert!(handler_names.contains(&"install"));
        assert!(handler_names.contains(&"shell"));
        assert!(handler_names.contains(&"homebrew"));
        assert!(handler_names.contains(&"nix"));
        assert!(handler_names.contains(&"external"));
        assert!(handler_names.contains(&"ignore"));
        assert!(handler_names.contains(&"symlink"));

        // Ignore rule sits at the highest priority tier and is a plain
        // pattern (no `!` prefix exists anymore).
        let ignore = rules.iter().find(|r| r.handler == "ignore").unwrap();
        assert_eq!(ignore.priority, 100);
        assert!(!ignore.pattern.starts_with('!'));
        assert!(!ignore.case_insensitive);

        let catchall = rules.iter().find(|r| r.pattern == "*").unwrap();
        assert_eq!(catchall.priority, 0);
    }

    /// Install rules sit at priority 20 — above the priority-10
    /// `*.sh|*.zsh|*.bash` shell glob — so an `install.sh` filename
    /// always routes to the install handler regardless of rule order.
    /// Without this, a defaulted shell `*.sh` would silently source the
    /// install hook instead of running it.
    #[test]
    fn install_rules_outrank_shell_glob() {
        let mappings = MappingsSection {
            path: "bin".into(),
            install: vec!["install.sh".into()],
            shell: vec!["*.sh".into()],
            homebrew: String::new(),
            nix: String::new(),
            externals: vec![],
            ignore: vec![],
            skip: vec![],
            gates: std::collections::HashMap::new(),
        };

        let rules = mappings_to_rules(&mappings);
        let install = rules.iter().find(|r| r.handler == "install").unwrap();
        let shell = rules.iter().find(|r| r.handler == "shell").unwrap();
        assert!(
            install.priority > shell.priority,
            "install priority ({}) must exceed shell priority ({}) so \
             install.sh wins over the *.sh shell glob.",
            install.priority,
            shell.priority,
        );
    }

    #[test]
    fn mappings_skip_emits_priority_50_skip_rules() {
        let mappings = MappingsSection {
            path: String::new(),
            install: vec![],
            shell: vec![],
            homebrew: String::new(),
            nix: String::new(),
            externals: vec![],
            ignore: vec![],
            skip: vec!["README".into(), "README.*".into(), "LICENSE".into()],
            gates: std::collections::HashMap::new(),
        };

        let rules = mappings_to_rules(&mappings);
        let skip_rules: Vec<&Rule> = rules.iter().filter(|r| r.handler == "skip").collect();
        assert_eq!(skip_rules.len(), 3);
        for rule in &skip_rules {
            assert_eq!(rule.priority, 50);
            assert!(rule.case_insensitive);
            assert!(!rule.pattern.starts_with('!'));
        }
    }

    #[test]
    fn to_handler_config_converts_correctly() {
        let env = TempEnvironment::builder().build();
        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();

        let hcfg = cfg.to_handler_config();
        assert_eq!(hcfg.force_home, cfg.symlink.force_home);
        assert_eq!(hcfg.force_app, cfg.symlink.force_app);
        assert_eq!(hcfg.app_aliases, cfg.symlink.app_aliases);
        assert_eq!(hcfg.protected_paths, cfg.symlink.protected_paths);
    }

    /// Hard cap on the seeded `force_app` defaults — see
    /// `docs/proposals/macos-paths.lex` §3.4.1. Adding entry 101 is
    /// supposed to be a forcing function to drop the weakest-justified
    /// existing entry; this test makes that forcing function *visible*
    /// rather than relying on review discipline alone.
    #[test]
    fn default_force_app_under_hundred_entry_cap() {
        let env = TempEnvironment::builder().build();
        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();
        assert!(
            cfg.symlink.force_app.len() <= 100,
            "force_app default has {} entries; cap is 100. \
             Drop the weakest-justified entry before adding another. \
             See docs/proposals/macos-paths.lex §3.4.1.",
            cfg.symlink.force_app.len()
        );
    }

    /// Compile-time sanity on the seeded force_app entries. These ship
    /// in the default config and must stay correctly capitalized to
    /// match the actual macOS Application Support folder names.
    #[test]
    fn default_force_app_seed_contains_expected_entries() {
        let env = TempEnvironment::builder().build();
        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();
        for expected in ["Code", "Cursor", "Zed", "Emacs"] {
            assert!(
                cfg.symlink.force_app.iter().any(|e| e == expected),
                "expected default force_app to contain `{expected}`; got {:?}",
                cfg.symlink.force_app
            );
        }
    }

    #[test]
    fn app_uses_library_default_is_true() {
        let env = TempEnvironment::builder().build();
        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();
        assert!(
            cfg.symlink.app_uses_library,
            "app_uses_library must default to true; macOS gets the Library \
             root, Linux already collapses app_support_dir to xdg_config_home"
        );
    }

    #[test]
    fn app_aliases_overridable_in_root_config() {
        let env = TempEnvironment::builder().build();
        env.fs
            .write_file(
                &env.dotfiles_root.join(".dodot.toml"),
                br#"
[symlink.app_aliases]
vscode = "Code"
warp = "dev.warp.Warp-Stable"
"#,
            )
            .unwrap();
        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let cfg = mgr.root_config().unwrap();
        assert_eq!(
            cfg.symlink.app_aliases.get("vscode").map(String::as_str),
            Some("Code")
        );
        assert_eq!(
            cfg.symlink.app_aliases.get("warp").map(String::as_str),
            Some("dev.warp.Warp-Stable")
        );
    }

    #[test]
    fn root_config_rejects_pack_os() {
        // `[pack] os` at root level would gate every pack against the
        // current host — almost always a misconfiguration. The
        // resolver refuses to load such a root config rather than
        // silently neutralising the dotfiles repo.
        let env = TempEnvironment::builder().build();
        env.fs
            .write_file(
                &env.dotfiles_root.join(".dodot.toml"),
                br#"
[pack]
os = ["darwin"]
"#,
            )
            .unwrap();

        let mgr = ConfigManager::new(&env.dotfiles_root).unwrap();
        let err = mgr.root_config().unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("root-level"), "missing reason: {msg}");
        assert!(msg.contains("[pack] os"), "missing key: {msg}");
        assert!(msg.contains("darwin"), "missing offending value: {msg}");
    }
}
