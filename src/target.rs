//! The exact latest stable version, asked from each vendor before anything is changed.

use crate::discover::{Install, Product};
use crate::version::Version;

/// Official version pointers. Each is the one the vendor's own installer reads.
pub const CLAUDE_LATEST: &str = "https://downloads.claude.ai/claude-code-releases/latest";
pub const CLAUDE_STABLE: &str = "https://downloads.claude.ai/claude-code-releases/stable";
pub const CODEX: &str = "https://releases.openai.com/codex/channels/latest";
pub const OPENCODE: &str = "https://opencode.ai/update/api/latest/cli/npm";
pub const ANTIGRAVITY: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/windows_amd64.json";

/// The pointer for a copy's product. Claude Code follows its own configured channel.
pub fn url(install: &Install, claude_channel: Option<&str>) -> Result<&'static str, &'static str> {
    if install.id == "claude-desktop-app" || install.id == "antigravity-desktop" {
        return Err("no official latest-version source for this app");
    }
    match install.product {
        Product::Claude => match claude_channel {
            None | Some("latest") => Ok(CLAUDE_LATEST),
            Some("stable") => Ok(CLAUDE_STABLE),
            Some(_) => Err("unknown Claude Code update channel"),
        },
        Product::Codex => Ok(CODEX),
        Product::OpenCode => Ok(OPENCODE),
        Product::Antigravity => Ok(ANTIGRAVITY),
    }
}

/// Reads one pointer's reply. Anything unexpected, or a pre-release, is an error.
pub fn parse(url: &str, body: &str) -> Result<Version, String> {
    let text = match url {
        CLAUDE_LATEST | CLAUDE_STABLE => Some(body.trim().to_string()),
        CODEX => json_string(body, "tag_name")
            .and_then(|tag| tag.strip_prefix("rust-v").map(str::to_string)),
        _ => json_string(body, "version"),
    };
    let version = text
        .as_deref()
        .and_then(Version::parse)
        .ok_or("the official source gave no readable version")?;
    if !version.is_stable() {
        return Err(format!(
            "the official source points at a pre-release: {version}"
        ));
    }
    Ok(version)
}

/// First `"key": "value"` in `text`. Enough for the flat fields read here.
pub fn json_string(text: &str, key: &str) -> Option<String> {
    let after = text.split(&format!("\"{key}\"")).nth(1)?;
    let value = after.trim_start().strip_prefix(':')?.trim_start();
    Some(value.strip_prefix('"')?.split('"').next()?.to_string())
}
