//! Finds each installed copy and decides how, if at all, it may be updated.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Claude,
    Codex,
    OpenCode,
    Antigravity,
}

impl Product {
    pub const ALL: [Product; 4] = [
        Product::Claude,
        Product::Codex,
        Product::OpenCode,
        Product::Antigravity,
    ];

    /// File stem of the command-line executable.
    pub fn command(self) -> &'static str {
        match self {
            Product::Claude => "claude",
            Product::Codex => "codex",
            Product::OpenCode => "opencode",
            Product::Antigravity => "agy",
        }
    }

    /// Certificate common names accepted for this vendor's binaries.
    pub fn signers(self) -> &'static [&'static str] {
        match self {
            Product::Claude => &["Anthropic, PBC"],
            Product::Codex => &["OpenAI OpCo, LLC"],
            Product::OpenCode => &["Anomaly Innovations, Inc https://anoma.ly/"],
            Product::Antigravity => &["Google LLC"],
        }
    }

    /// Environment that stops a tool updating itself while we only look at it.
    pub fn probe_env(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Product::Claude => &[("DISABLE_AUTOUPDATER", "1")],
            Product::Codex => &[],
            Product::OpenCode => &[("OPENCODE_DISABLE_AUTOUPDATE", "1")],
            Product::Antigravity => &[("AGY_CLI_DISABLE_AUTO_UPDATE", "true")],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The tool's own update subcommand, run on the exact copy found.
    SelfUpdate(&'static [&'static str]),
    /// Detected and reported, never touched.
    ReportOnly(&'static str),
}

#[derive(Debug, Clone)]
pub struct Install {
    pub id: String,
    pub product: Product,
    pub exe: PathBuf,
    pub route: Route,
    /// A running process under any of these means the copy is in use.
    pub roots: Vec<PathBuf>,
    /// Set for desktop apps that have no command line to ask.
    pub app_version: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Appx {
    pub name: String,
    pub version: String,
    pub location: PathBuf,
}

/// Every location discovery looks at, so tests can point it at a fake tree.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub home: PathBuf,
    pub local: PathBuf,
    pub roaming: PathBuf,
    pub path: Vec<PathBuf>,
    pub appx: Vec<Appx>,
}

fn install(id: &str, product: Product, exe: PathBuf, route: Route) -> Install {
    Install {
        id: id.to_string(),
        product,
        roots: vec![exe.clone()],
        exe,
        route,
        app_version: None,
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

fn winget_package(places: &Places, id: &str, exe: &str) -> Option<PathBuf> {
    let prefix = format!("{id}_").to_lowercase();
    subdirs(&places.local.join("Microsoft\\WinGet\\Packages"))
        .into_iter()
        .filter(|d| {
            d.file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&prefix))
        })
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

/// Newest `claude.exe` under a Claude desktop `claude-code\<version>[\<hash>]` tree.
fn desktop_managed_claude(places: &Places) -> Option<PathBuf> {
    let mut bases = vec![places.roaming.join("Claude\\claude-code")];
    for dir in subdirs(&places.local.join("Claude-Data")) {
        bases.push(dir.join("claude-code"));
    }
    for dir in subdirs(&places.local.join("Packages")) {
        if dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("Claude_"))
        {
            bases.push(dir.join("LocalCache\\Roaming\\Claude\\claude-code"));
        }
    }
    let mut found: Vec<(crate::version::Version, PathBuf)> = Vec::new();
    for base in bases {
        for version_dir in subdirs(&base) {
            let name = version_dir.file_name()?.to_string_lossy().into_owned();
            let Some(version) = crate::version::Version::parse(&name) else {
                continue;
            };
            let mut candidates = vec![version_dir.join("claude.exe")];
            candidates.extend(
                subdirs(&version_dir)
                    .into_iter()
                    .map(|d| d.join("claude.exe")),
            );
            if let Some(exe) = candidates.into_iter().find(|p| p.is_file()) {
                found.push((version, exe));
            }
        }
    }
    found.sort_by(|a, b| a.0.nums.cmp(&b.0.nums));
    found.pop().map(|(_, p)| p)
}

pub fn discover(places: &Places) -> Vec<Install> {
    let mut out = Vec::new();
    let home = &places.home;
    let local = &places.local;

    let native = home.join(".local\\bin\\claude.exe");
    if native.is_file() {
        let mut i = install(
            "claude-native",
            Product::Claude,
            native,
            Route::SelfUpdate(&["update"]),
        );
        i.roots.push(home.join(".local\\share\\claude"));
        out.push(i);
    }
    if let Some(exe) = desktop_managed_claude(places) {
        out.push(install(
            "claude-desktop-managed",
            Product::Claude,
            exe,
            Route::ReportOnly("the Claude desktop app manages this copy"),
        ));
    }

    let codex = local.join("Programs\\OpenAI\\Codex\\bin\\codex.exe");
    if codex.is_file() {
        out.push(install(
            "codex-standalone",
            Product::Codex,
            codex,
            Route::ReportOnly("not updated: multi-file install with no verified way back"),
        ));
    }

    let opencode = home.join(".opencode\\bin\\opencode.exe");
    if opencode.is_file() {
        out.push(install(
            "opencode-standalone",
            Product::OpenCode,
            opencode,
            Route::SelfUpdate(&["upgrade"]),
        ));
    }
    let bundled = local.join("Programs\\ai.opencode.desktop\\opencode-cli.exe");
    if bundled.is_file() {
        out.push(install(
            "opencode-desktop-bundled",
            Product::OpenCode,
            bundled,
            Route::ReportOnly("the OpenCode desktop app updates its bundled CLI"),
        ));
    }

    let agy = local.join("agy\\bin\\agy.exe");
    if agy.is_file() {
        out.push(install(
            "antigravity-cli",
            Product::Antigravity,
            agy,
            Route::ReportOnly(
                "not updated: no official way back, and agy's own updater would undo a restore",
            ),
        ));
    }
    let desktop = local.join("Programs\\antigravity\\Antigravity.exe");
    if desktop.is_file() {
        out.push(install(
            "antigravity-desktop",
            Product::Antigravity,
            desktop,
            Route::ReportOnly("the Antigravity app updates itself"),
        ));
    }

    for (product, package) in [
        (Product::Claude, "Anthropic.ClaudeCode"),
        (Product::Codex, "OpenAI.Codex"),
        (Product::OpenCode, "Anomaly.OpenCode"),
    ] {
        let exe = format!("{}.exe", product.command());
        // The Codex portable zip keeps its target triple in the file name.
        let long = format!("{}-x86_64-pc-windows-msvc.exe", product.command());
        if let Some(path) =
            winget_package(places, package, &exe).or_else(|| winget_package(places, package, &long))
        {
            let id = format!("{}-winget", product.command());
            let why = "not updated: WinGet documents no rollback for portable packages";
            out.push(install(&id, product, path, Route::ReportOnly(why)));
        }
    }

    for appx in &places.appx {
        let (id, product, exe) = match appx.name.as_str() {
            "OpenAI.Codex" => (
                "codex-desktop-bundled",
                Product::Codex,
                "app\\resources\\codex.exe",
            ),
            "Claude" => ("claude-desktop-app", Product::Claude, "app\\claude.exe"),
            _ => continue,
        };
        let mut i = install(
            id,
            product,
            appx.location.join(exe),
            Route::ReportOnly("Windows app package; updated by the app or Store"),
        );
        if id == "claude-desktop-app" {
            i.app_version = Some(appx.version.clone());
        }
        out.push(i);
    }

    // Anything else on PATH is reported so it is not silently ignored.
    for product in Product::ALL {
        let mut n = 0;
        for dir in &places.path {
            for ext in ["exe", "cmd"] {
                let p = dir.join(format!("{}.{ext}", product.command()));
                if !p.is_file() || out.iter().any(|i| same_file(&i.exe, &p)) {
                    continue;
                }
                n += 1;
                let why = if ext == "cmd" {
                    "script shim (npm or similar); update it with its package manager"
                } else {
                    "unrecognised install location"
                };
                let id = format!("{}-path-{n}", product.command());
                out.push(install(&id, product, p, Route::ReportOnly(why)));
            }
        }
    }
    out
}

/// Compares after resolving links, so a winget `Links` alias is not counted twice.
pub fn same_file(a: &Path, b: &Path) -> bool {
    let key = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .to_lowercase()
    };
    key(a) == key(b)
}
